//! Pure-Rust spatial / geometry & geographic-fencing parser:
//! - Standard WKB (LE / BE)
//! - MySQL spatial binary (`4-byte LE SRID` + WKB)
//! - PostGIS EWKB (`0x20000000` SRID, `0x80000000` Z, `0x40000000` M)
//! - WKT & GeoJSON text detection
//! Supports: POINT, LINESTRING, POLYGON (geofences), MULTIPOINT,
//! MULTILINESTRING, MULTIPOLYGON, and GEOMETRYCOLLECTION.

use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub struct ParsedGeometry {
    pub wkt: String,
    pub srid: Option<u32>,
    pub geojson: Value,
    pub summary: String,
    pub bbox: Option<[f64; 4]>, // [min_x, min_y, max_x, max_y]
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn read_u8(&mut self) -> Option<u8> {
        let b = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    fn read_u32(&mut self, le: bool) -> Option<u32> {
        let s = self.data.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        let arr: [u8; 4] = s.try_into().ok()?;
        Some(if le { u32::from_le_bytes(arr) } else { u32::from_be_bytes(arr) })
    }

    fn read_f64(&mut self, le: bool) -> Option<f64> {
        let s = self.data.get(self.pos..self.pos + 8)?;
        self.pos += 8;
        let arr: [u8; 8] = s.try_into().ok()?;
        Some(if le { f64::from_le_bytes(arr) } else { f64::from_be_bytes(arr) })
    }
}

fn fmt_num(v: f64) -> String {
    let s = format!("{v:.6}");
    let t = s.trim_end_matches('0').trim_end_matches('.');
    if t == "-0" || t.is_empty() { "0".to_string() } else { t.to_string() }
}

fn update_bbox(bbox: &mut Option<[f64; 4]>, x: f64, y: f64) {
    match bbox {
        Some(b) => {
            if x < b[0] { b[0] = x; }
            if y < b[1] { b[1] = y; }
            if x > b[2] { b[2] = x; }
            if y > b[3] { b[3] = y; }
        }
        None => *bbox = Some([x, y, x, y]),
    }
}

fn parse_coord(cur: &mut Cursor<'_>, le: bool, has_z: bool, has_m: bool, bbox: &mut Option<[f64; 4]>) -> Option<Vec<f64>> {
    let x = cur.read_f64(le)?;
    let y = cur.read_f64(le)?;
    update_bbox(bbox, x, y);
    let mut coords = vec![x, y];
    if has_z {
        coords.push(cur.read_f64(le)?);
    }
    if has_m {
        let _ = cur.read_f64(le)?;
    }
    Some(coords)
}

fn parse_wkb_inner(cur: &mut Cursor<'_>, depth: usize, srid_out: &mut Option<u32>, bbox: &mut Option<[f64; 4]>) -> Option<(String, Value, String)> {
    if depth > 6 {
        return None;
    }
    let byte_order = cur.read_u8()?;
    let le = match byte_order {
        0 => false,
        1 => true,
        _ => return None,
    };
    let raw_type = cur.read_u32(le)?;
    let has_z = (raw_type & 0x8000_0000) != 0;
    let has_m = (raw_type & 0x4000_0000) != 0;
    let has_srid = (raw_type & 0x2000_0000) != 0;
    if has_srid {
        *srid_out = Some(cur.read_u32(le)?);
    }
    let base_type = raw_type & 0x0fff_ffff;
    let (gtype, z_flag, m_flag) = if (1000..4000).contains(&base_type) {
        let kind = base_type % 1000;
        let band = base_type / 1000;
        (kind, band == 1 || band == 3, band == 2 || band == 3)
    } else {
        (base_type, has_z, has_m)
    };

    match gtype {
        1 => {
            // POINT
            let c = parse_coord(cur, le, z_flag, m_flag, bbox)?;
            let wkt = format!("POINT ({})", c.iter().map(|v| fmt_num(*v)).collect::<Vec<_>>().join(" "));
            let sum = format!("POINT ({}, {})", fmt_num(c[0]), fmt_num(c[1]));
            let gj = json!({ "type": "Point", "coordinates": c });
            Some((wkt, gj, sum))
        }
        2 => {
            // LINESTRING
            let n = cur.read_u32(le)? as usize;
            if n > 200_000 { return None; }
            let mut pts = Vec::with_capacity(n.min(4096));
            for _ in 0..n {
                pts.push(parse_coord(cur, le, z_flag, m_flag, bbox)?);
            }
            let wkt_pts = pts.iter().map(|c| c.iter().map(|v| fmt_num(*v)).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join(", ");
            Some((format!("LINESTRING ({wkt_pts})"), json!({ "type": "LineString", "coordinates": pts }), format!("LINESTRING ({n} pts)")))
        }
        3 => {
            // POLYGON (geofence)
            let rings_n = cur.read_u32(le)? as usize;
            if rings_n > 50_000 { return None; }
            let mut rings = Vec::with_capacity(rings_n.min(256));
            let mut total_pts = 0usize;
            for _ in 0..rings_n {
                let n = cur.read_u32(le)? as usize;
                if n > 200_000 { return None; }
                let mut ring = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    ring.push(parse_coord(cur, le, z_flag, m_flag, bbox)?);
                }
                total_pts += n;
                rings.push(ring);
            }
            let wkt_rings = rings.iter().map(|r| {
                let pts = r.iter().map(|c| c.iter().map(|v| fmt_num(*v)).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join(", ");
                format!("({pts})")
            }).collect::<Vec<_>>().join(", ");
            Some((format!("POLYGON ({wkt_rings})"), json!({ "type": "Polygon", "coordinates": rings }), format!("POLYGON ({rings_n} ring, {total_pts} pts)")))
        }
        4 => {
            // MULTIPOINT
            let n = cur.read_u32(le)? as usize;
            if n > 100_000 { return None; }
            let mut coords = Vec::new();
            let mut wk = Vec::new();
            for _ in 0..n {
                let (w, g, _) = parse_wkb_inner(cur, depth + 1, srid_out, bbox)?;
                if let Some(c) = g.get("coordinates") { coords.push(c.clone()); }
                wk.push(w.trim_start_matches("POINT ").to_string());
            }
            Some((format!("MULTIPOINT ({})", wk.join(", ")), json!({ "type": "MultiPoint", "coordinates": coords }), format!("MULTIPOINT ({n} pts)")))
        }
        5 => {
            // MULTILINESTRING
            let n = cur.read_u32(le)? as usize;
            if n > 50_000 { return None; }
            let mut coords = Vec::new();
            let mut wk = Vec::new();
            for _ in 0..n {
                let (w, g, _) = parse_wkb_inner(cur, depth + 1, srid_out, bbox)?;
                if let Some(c) = g.get("coordinates") { coords.push(c.clone()); }
                wk.push(w.trim_start_matches("LINESTRING ").to_string());
            }
            Some((format!("MULTILINESTRING ({})", wk.join(", ")), json!({ "type": "MultiLineString", "coordinates": coords }), format!("MULTILINESTRING ({n} lines)")))
        }
        6 => {
            // MULTIPOLYGON
            let n = cur.read_u32(le)? as usize;
            if n > 50_000 { return None; }
            let mut coords = Vec::new();
            let mut wk = Vec::new();
            for _ in 0..n {
                let (w, g, _) = parse_wkb_inner(cur, depth + 1, srid_out, bbox)?;
                if let Some(c) = g.get("coordinates") { coords.push(c.clone()); }
                wk.push(w.trim_start_matches("POLYGON ").to_string());
            }
            Some((format!("MULTIPOLYGON ({})", wk.join(", ")), json!({ "type": "MultiPolygon", "coordinates": coords }), format!("MULTIPOLYGON ({n} polys)")))
        }
        7 => {
            // GEOMETRYCOLLECTION
            let n = cur.read_u32(le)? as usize;
            if n > 50_000 { return None; }
            let mut geoms = Vec::new();
            let mut wk = Vec::new();
            for _ in 0..n {
                let (w, g, _) = parse_wkb_inner(cur, depth + 1, srid_out, bbox)?;
                geoms.push(g);
                wk.push(w);
            }
            Some((format!("GEOMETRYCOLLECTION ({})", wk.join(", ")), json!({ "type": "GeometryCollection", "geometries": geoms }), format!("GEOMETRYCOLLECTION ({n})")))
        }
        _ => None,
    }
}

/// Attempts to parse MySQL (`4-byte LE SRID + WKB`) or standard WKB / PostGIS EWKB bytes.
pub fn parse_wkb_geometry(bytes: &[u8]) -> Option<ParsedGeometry> {
    if bytes.len() < 21 {
        return None;
    }
    // Try standard WKB / PostGIS EWKB first
    let mut srid = None;
    let mut bbox = None;
    let mut cur = Cursor::new(bytes);
    if let Some((wkt, geojson, summary)) = parse_wkb_inner(&mut cur, 0, &mut srid, &mut bbox) {
        if cur.pos == bytes.len() {
            let full_sum = if let Some(sr) = srid { format!("{summary} · SRID {sr}") } else { summary };
            return Some(ParsedGeometry { wkt, srid, geojson, summary: full_sum, bbox });
        }
    }
    // Try MySQL internal format: 4-byte LE SRID + WKB
    if bytes.len() >= 25 {
        let mysql_srid = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let mut srid2 = if mysql_srid > 0 { Some(mysql_srid) } else { None };
        let mut bbox2 = None;
        let mut cur2 = Cursor::new(&bytes[4..]);
        if let Some((wkt, geojson, summary)) = parse_wkb_inner(&mut cur2, 0, &mut srid2, &mut bbox2) {
            if cur2.pos == bytes.len() - 4 {
                let full_sum = if let Some(sr) = srid2 { format!("{summary} · SRID {sr}") } else { summary };
                return Some(ParsedGeometry { wkt, srid: srid2, geojson, summary: full_sum, bbox: bbox2 });
            }
        }
    }
    None
}

/// Attempts to parse a PostGIS EWKB hex string (e.g. `0101000020E6100000...`).
pub fn parse_ewkb_hex(hex: &str) -> Option<ParsedGeometry> {
    let h = hex.trim().strip_prefix("0x").or_else(|| hex.trim().strip_prefix("0X")).unwrap_or(hex.trim());
    if h.len() < 42 || !h.len().is_multiple_of(2) || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = Vec::with_capacity(h.len() / 2);
    for i in (0..h.len()).step_by(2) {
        bytes.push(u8::from_str_radix(&h[i..i + 2], 16).ok()?);
    }
    parse_wkb_geometry(&bytes)
}

/// Detects WKT geometry strings (e.g., `POINT(77.2 28.6)` or `POLYGON((...))`).
pub fn is_wkt_geometry(s: &str) -> bool {
    let u = s.trim_start();
    let up = u.chars().take(20).collect::<String>().to_ascii_uppercase();
    (up.starts_with("POINT")
        || up.starts_with("LINESTRING")
        || up.starts_with("POLYGON")
        || up.starts_with("MULTIPOINT")
        || up.starts_with("MULTILINESTRING")
        || up.starts_with("MULTIPOLYGON")
        || up.starts_with("GEOMETRYCOLLECTION"))
        && u.contains('(')
        && u.ends_with(')')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mysql_srid_point_and_postgis_polygon() {
        // MySQL SRID=4326 + LE POINT(77.2090, 28.6139)
        let mut mysql_pt = Vec::new();
        mysql_pt.extend_from_slice(&4326u32.to_le_bytes());
        mysql_pt.push(1);
        mysql_pt.extend_from_slice(&1u32.to_le_bytes());
        mysql_pt.extend_from_slice(&77.2090f64.to_le_bytes());
        mysql_pt.extend_from_slice(&28.6139f64.to_le_bytes());
        let g = parse_wkb_geometry(&mysql_pt).expect("parse mysql point");
        assert_eq!(g.srid, Some(4326));
        assert!(g.wkt.starts_with("POINT (77.209 28.6139)"));
        assert!(g.summary.contains("SRID 4326"));

        // PostGIS EWKB Polygon (geofence square) with SRID=4326
        let mut poly = Vec::new();
        poly.push(1);
        poly.extend_from_slice(&(3u32 | 0x2000_0000).to_le_bytes());
        poly.extend_from_slice(&4326u32.to_le_bytes());
        poly.extend_from_slice(&1u32.to_le_bytes()); // 1 ring
        poly.extend_from_slice(&5u32.to_le_bytes()); // 5 points
        for (x, y) in [(0.0f64, 0.0f64), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (0.0, 0.0)] {
            poly.extend_from_slice(&x.to_le_bytes());
            poly.extend_from_slice(&y.to_le_bytes());
        }
        let hex: String = poly.iter().map(|b| format!("{b:02x}")).collect();
        let gp = parse_ewkb_hex(&hex).expect("parse polygon ewkb");
        assert_eq!(gp.srid, Some(4326));
        assert!(gp.summary.contains("POLYGON"));
        assert_eq!(gp.bbox, Some([0.0, 0.0, 1.0, 1.0]));
    }
}
