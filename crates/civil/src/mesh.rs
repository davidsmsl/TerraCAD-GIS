//! Triangle meshes read from STL (ASCII or binary) and Wavefront OBJ files.
//!
//! These are the exchange files an external 3D modeler writes ([`crate::modeler`]); the engine turns the
//! result into polyface meshes. Identical vertices are merged, so a mesh read from STL (which repeats
//! every corner) keeps one vertex per corner. Every reader refuses input past its limits with a reason
//! instead of allocating for it.

use std::collections::HashMap;

/// The most triangles read from one file.
pub const MAX_TRIANGLES: usize = 2_000_000;

/// The file formats read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Stl,
    Obj,
}

impl Format {
    /// The format named by a file's extension (`stl` or `obj`, in any case).
    pub fn from_path(path: &str) -> Option<Format> {
        let ext = std::path::Path::new(path).extension()?.to_string_lossy().to_ascii_lowercase();
        match ext.as_str() {
            "stl" => Some(Format::Stl),
            "obj" => Some(Format::Obj),
            _ => None,
        }
    }
}

/// Vertices and the triangles between them (indices into `vertices`, from 0).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<[f64; 3]>,
    pub triangles: Vec<[usize; 3]>,
}

impl Mesh {
    /// The smallest box holding every vertex, as `(min, max)`; `None` for an empty mesh.
    pub fn bounds(&self) -> Option<([f64; 3], [f64; 3])> {
        let first = *self.vertices.first()?;
        Some(self.vertices.iter().fold((first, first), |(lo, hi), v| {
            ([lo[0].min(v[0]), lo[1].min(v[1]), lo[2].min(v[2])], [hi[0].max(v[0]), hi[1].max(v[1]), hi[2].max(v[2])])
        }))
    }
}

/// Builds a mesh, merging corners that are exactly equal.
#[derive(Default)]
struct Builder {
    mesh: Mesh,
    index: HashMap<[u64; 3], usize>,
}

impl Builder {
    fn vertex(&mut self, v: [f64; 3]) -> usize {
        let key = v.map(|c| if c == 0.0 { 0 } else { c.to_bits() });
        *self.index.entry(key).or_insert_with(|| {
            self.mesh.vertices.push(v);
            self.mesh.vertices.len() - 1
        })
    }

    /// Add a triangle; one with two equal corners adds nothing.
    fn triangle(&mut self, a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> Result<(), String> {
        if self.mesh.triangles.len() >= MAX_TRIANGLES {
            return Err(format!("la pieza tiene más de {MAX_TRIANGLES} triángulos"));
        }
        let t = [self.vertex(a), self.vertex(b), self.vertex(c)];
        if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] {
            self.mesh.triangles.push(t);
        }
        Ok(())
    }
}

fn finite(v: [f64; 3]) -> Result<[f64; 3], String> {
    if v.iter().all(|c| c.is_finite()) { Ok(v) } else { Err("el archivo tiene coordenadas que no son números finitos".into()) }
}

/// Read a mesh in `format`.
pub fn read(bytes: &[u8], format: Format) -> Result<Mesh, String> {
    let mesh = match format {
        Format::Stl => read_stl(bytes)?,
        Format::Obj => read_obj(bytes)?,
    };
    if mesh.triangles.is_empty() {
        return Err("el archivo no tiene ningún triángulo".into());
    }
    Ok(mesh)
}

/// Read an STL file, binary or ASCII.
pub fn read_stl(bytes: &[u8]) -> Result<Mesh, String> {
    // A binary STL is exactly 84 bytes plus 50 per triangle; an ASCII one starts with "solid" and has
    // "facet" in it. A binary file whose header happens to start with "solid" is told apart by its size.
    if bytes.len() >= 84 {
        let n = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        if n.checked_mul(50).and_then(|b| b.checked_add(84)) == Some(bytes.len()) {
            return read_stl_binary(bytes, n);
        }
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "no es un STL válido (ni binario ni de texto)".to_string())?;
    if !text.trim_start().starts_with("solid") {
        return Err("no es un STL válido (ni binario ni de texto)".into());
    }
    read_stl_ascii(text)
}

fn read_stl_binary(bytes: &[u8], n: usize) -> Result<Mesh, String> {
    if n > MAX_TRIANGLES {
        return Err(format!("la pieza tiene {n} triángulos; el máximo es {MAX_TRIANGLES}"));
    }
    let mut b = Builder::default();
    let (records, _) = bytes[84..].as_chunks::<50>();
    for rec in records {
        let f = |i: usize| f64::from(f32::from_le_bytes([rec[i], rec[i + 1], rec[i + 2], rec[i + 3]]));
        let corner = |k: usize| finite([f(12 + k * 12), f(16 + k * 12), f(20 + k * 12)]);
        b.triangle(corner(0)?, corner(1)?, corner(2)?)?;
    }
    Ok(b.mesh)
}

fn read_stl_ascii(text: &str) -> Result<Mesh, String> {
    let mut b = Builder::default();
    let mut corners: Vec<[f64; 3]> = Vec::with_capacity(3);
    for (no, line) in text.lines().enumerate() {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("vertex") => {
                let v = xyz(&mut words).ok_or_else(|| format!("línea {}: vértice mal escrito", no + 1))?;
                corners.push(finite(v)?);
                if corners.len() > 3 {
                    return Err(format!("línea {}: una cara tiene más de tres vértices", no + 1));
                }
            }
            Some("endloop") => {
                if let [a, bb, c] = corners[..] {
                    b.triangle(a, bb, c)?;
                } else {
                    return Err(format!("línea {}: una cara no tiene tres vértices", no + 1));
                }
                corners.clear();
            }
            _ => {}
        }
    }
    Ok(b.mesh)
}

fn xyz<'a>(words: &mut impl Iterator<Item = &'a str>) -> Option<[f64; 3]> {
    let mut v = [0.0; 3];
    for c in &mut v {
        *c = words.next()?.parse().ok()?;
    }
    Some(v)
}

/// Read a Wavefront OBJ file: its `v` vertices and `f` faces (polygons are split into triangles
/// around their first corner). Texture and normal indices are ignored.
pub fn read_obj(bytes: &[u8]) -> Result<Mesh, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut points: Vec<[f64; 3]> = Vec::new();
    let mut b = Builder::default();
    for (no, line) in text.lines().enumerate() {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("v") => {
                if points.len() >= MAX_TRIANGLES * 3 {
                    return Err(format!("el archivo tiene más de {} vértices", MAX_TRIANGLES * 3));
                }
                let v = xyz(&mut words).ok_or_else(|| format!("línea {}: vértice mal escrito", no + 1))?;
                points.push(finite(v)?);
            }
            Some("f") => {
                let mut face: Vec<[f64; 3]> = Vec::new();
                for w in words {
                    let ix: i64 = w.split('/').next().unwrap_or("").parse().map_err(|_| format!("línea {}: cara mal escrita", no + 1))?;
                    // Negative indices count back from the last vertex read.
                    let at = if ix > 0 {
                        usize::try_from(ix - 1).ok()
                    } else {
                        usize::try_from(ix.unsigned_abs()).ok().filter(|&n| n > 0).and_then(|n| points.len().checked_sub(n))
                    };
                    let p = at.and_then(|i| points.get(i)).ok_or_else(|| format!("línea {}: la cara usa un vértice que no existe", no + 1))?;
                    face.push(*p);
                }
                if face.len() < 3 {
                    return Err(format!("línea {}: una cara tiene menos de tres vértices", no + 1));
                }
                for i in 1..face.len() - 1 {
                    b.triangle(face[0], face[i], face[i + 1])?;
                }
            }
            _ => {}
        }
    }
    Ok(b.mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASCII_CUBE_FACE: &str = "solid a\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 1 1 0\nendloop\nendfacet\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 1 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid a\n";

    fn binary(tris: &[[[f32; 3]; 3]], header: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8; 80];
        out[..header.len()].copy_from_slice(header);
        out.extend((tris.len() as u32).to_le_bytes());
        for t in tris {
            out.extend([0u8; 12]);
            for c in t {
                for x in c {
                    out.extend(x.to_le_bytes());
                }
            }
            out.extend([0u8; 2]);
        }
        out
    }

    #[test]
    fn ascii_stl_shares_the_corners_of_adjacent_triangles() {
        let m = read(ASCII_CUBE_FACE.as_bytes(), Format::Stl).unwrap();
        assert_eq!(m.triangles.len(), 2);
        assert!(m.vertices.len() < 6, "corners are merged: {}", m.vertices.len());
    }

    #[test]
    fn binary_stl_is_read_even_when_its_header_says_solid() {
        let tris = [[[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 3.0]]];
        for header in [&b"binary"[..], &b"solid but binary"[..]] {
            let m = read(&binary(&tris, header), Format::Stl).unwrap();
            assert_eq!(m.triangles.len(), 1);
            let (lo, hi) = m.bounds().unwrap();
            assert!(hi[2] > lo[2], "the third dimension survives");
        }
    }

    #[test]
    fn obj_polygons_become_triangles() {
        let obj = "# cuadrado\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1/1/1 2/2/2 3/3/3 4/4/4\nf -4 -3 -2\n";
        let m = read(obj.as_bytes(), Format::Obj).unwrap();
        assert_eq!(m.triangles.len(), 3);
        assert_eq!(m.vertices.len(), 4);
    }

    #[test]
    fn hostile_input_is_refused_with_a_reason() {
        for (bytes, fmt) in [
            (&b""[..], Format::Stl),
            (&b"not a mesh"[..], Format::Stl),
            (&b"solid x\nvertex 1 2\nendloop\n"[..], Format::Stl),
            (&b"solid x\nvertex 1 2 nan\nvertex 0 0 0\nvertex 1 1 1\nendloop\n"[..], Format::Stl),
            (&b"v 0 0 0\nf 1 2 3\n"[..], Format::Obj),
            (&b"v 0 0 0\nf 1 -9 1\n"[..], Format::Obj),
            (&b"f 0 0 0\n"[..], Format::Obj),
            (&b"\xff\xfe"[..], Format::Obj),
        ] {
            assert!(read(bytes, fmt).is_err(), "{:?}", String::from_utf8_lossy(bytes));
        }
        // A binary header claiming more triangles than the file holds is not read as binary.
        let mut lying = binary(&[[[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]], b"x");
        lying[80..84].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(read(&lying, Format::Stl).is_err());
    }

    #[test]
    fn formats_come_from_the_extension() {
        assert_eq!(Format::from_path("C:/piezas/Soporte.STL"), Some(Format::Stl));
        assert_eq!(Format::from_path("pieza.obj"), Some(Format::Obj));
        assert_eq!(Format::from_path("pieza.glb"), None);
    }
}
