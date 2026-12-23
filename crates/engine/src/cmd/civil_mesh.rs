//! Civil-ING 3D parts: triangle meshes from STL or OBJ files, and parts made by an external 3D modeler.
//!
//! The modeler is a separate program the person installs and describes in the settings folder
//! (`cadcraft_civil::modeler`); it is never linked into the application. Both commands put the mesh in
//! the drawing as polyface meshes on the `PIEZAS-3D` layer.

use cadcraft_civil::mesh::{self, Format, Mesh};
use cadcraft_civil::modeler;
use cadcraft_doc::{EntityKind, PolyfaceMesh};
use cadcraft_geom::Vec3;
use serde_json::{Value, json};

use super::civil::{Ask, Q, on_layer};
use super::{CommandSpec, bad, f64_or, str_param};
use crate::{Result, Session};

const L_PARTS: &str = "PIEZAS-3D";
/// The most triangles one command adds.
const MAX_TRIANGLES: usize = 400_000;
/// DXF keeps a polyface mesh's vertex and face counts in 16-bit fields, so a bigger part is split
/// into several meshes of at most this many vertices and faces each.
const MAX_PER_MESH: usize = 32_000;
/// The largest STL or OBJ file read.
#[cfg(not(target_arch = "wasm32"))]
const MAX_FILE: usize = 256 * 1024 * 1024;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("civil.mesh.import", "Import 3D Mesh...", run_import)
            .menu(&["Civil-ING", "Import 3D Mesh..."])
            .params("{path: .stl or .obj file, at?: [x,y] or [x,y,z] (where the part's lowest corner goes; default: where the file puts it), scale?: 1, layer?} → {triangles, vertices, meshes, bounds}")
            .interactive(|_| Ok(Box::new(Ask::new("civil.mesh.import", "CIVIL.MESH.IMPORT", &IMPORT_QS)))),
        CommandSpec::new("civil.model3d", "3D Part from Script...", run_model)
            .menu(&["Civil-ING", "3D Part from Script..."])
            .params("{script? (instructions in the external modeler's own language) or script_path? (a file holding them), at?, scale?: 1, layer?} → {modeler, triangles, vertices, meshes, bounds, report}; runs the external modeler described in modelador-externo.json in the settings folder")
            .interactive(|_| Ok(Box::new(Ask::new("civil.model3d", "CIVIL.MODEL3D", &MODEL_QS)))),
    ]
}

const IMPORT_QS: [Q; 2] = [
    Q { key: "path", prompt: "3D mesh file (STL or OBJ)", default: None, number: false },
    Q { key: "scale", prompt: "Scale", default: Some("1"), number: true },
];
const MODEL_QS: [Q; 2] = [
    Q { key: "script_path", prompt: "File with the modeling script", default: None, number: false },
    Q { key: "scale", prompt: "Scale", default: Some("1"), number: true },
];

#[cfg(not(target_arch = "wasm32"))]
fn read_file(cmd: &str, path: &str) -> Result<Vec<u8>> {
    crate::file_access::check_read(path).map_err(crate::EngineError::Other)?;
    crate::capped_read::read_capped(std::path::Path::new(path), MAX_FILE).map_err(|e| bad(cmd, format!("{path}: {e}")))
}

#[cfg(target_arch = "wasm32")]
fn read_file(cmd: &str, _: &str) -> Result<Vec<u8>> {
    Err(bad(cmd, "this build has no file system: use the desktop app"))
}

fn run_import(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "civil.mesh.import";
    let path = str_param(p, "path").filter(|x| !x.trim().is_empty()).ok_or_else(|| bad(CMD, "`path` is required"))?;
    let format = Format::from_path(path).ok_or_else(|| bad(CMD, "the file must be .stl or .obj"))?;
    let bytes = read_file(CMD, path)?;
    let m = mesh::read(&bytes, format).map_err(|e| bad(CMD, format!("{path}: {e}")))?;
    let mut out = draw(s, p, &m, CMD)?;
    out["message"] = json!(format!("Imported {path}: {} triangles on layer {}.", m.triangles.len(), out["layer"].as_str().unwrap_or(L_PARTS)));
    Ok(out)
}

fn run_model(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "civil.model3d";
    let script = match (str_param(p, "script").filter(|x| !x.trim().is_empty()), str_param(p, "script_path").filter(|x| !x.trim().is_empty())) {
        (Some(text), _) => text.to_string(),
        (None, Some(path)) => {
            let bytes = read_file(CMD, path)?;
            String::from_utf8(bytes).map_err(|_| bad(CMD, format!("{path} is not a UTF-8 text file")))?
        }
        (None, None) => return Err(bad(CMD, "`script` or `script_path` is required")),
    };
    let dir = crate::settings_dir::current().ok_or_else(|| bad(CMD, "there is no settings folder, so no external modeler is set up"))?;
    let m = modeler::load(&dir).map_err(|e| bad(CMD, e))?.ok_or_else(|| {
        bad(
            CMD,
            format!(
                "no external modeler is set up: install one and describe it in {} (see examples/modelador-externo)",
                dir.join(modeler::CONFIG_FILE).display()
            ),
        )
    })?;
    let got = modeler::run(&m, &script).map_err(|e| bad(CMD, e))?;
    let mut out = draw(s, p, &got.mesh, CMD)?;
    out["modeler"] = json!(m.name);
    out["report"] = json!(got.report);
    out["message"] =
        json!(format!("{} made a part of {} triangles on layer {}.", m.name, got.mesh.triangles.len(), out["layer"].as_str().unwrap_or(L_PARTS)));
    Ok(out)
}

/// The point `at` ([x, y] or [x, y, z]) if given.
fn at(p: &Value, cmd: &str) -> Result<Option<[f64; 3]>> {
    let Some(v) = p.get("at") else { return Ok(None) };
    let n: Option<Vec<f64>> = v.as_array().map(|a| a.iter().map(Value::as_f64).collect::<Option<Vec<f64>>>()).unwrap_or(None);
    match n.as_deref() {
        Some([x, y]) if x.is_finite() && y.is_finite() => Ok(Some([*x, *y, 0.0])),
        Some([x, y, z]) if [x, y, z].iter().all(|c| c.is_finite()) => Ok(Some([*x, *y, *z])),
        _ => Err(bad(cmd, "`at` must be [x, y] or [x, y, z]")),
    }
}

/// Add `m`, scaled and moved as `p` says, as polyface meshes; returns the counts and the bounds.
fn draw(s: &mut Session, p: &Value, m: &Mesh, cmd: &str) -> Result<Value> {
    if m.triangles.len() > MAX_TRIANGLES {
        return Err(bad(cmd, format!("the part has {} triangles; the limit is {MAX_TRIANGLES}", m.triangles.len())));
    }
    let scale = f64_or(p, "scale", 1.0);
    if !(scale.is_finite() && scale > 0.0) {
        return Err(bad(cmd, "`scale` must be a positive number"));
    }
    let (lo, _) = m.bounds().ok_or_else(|| bad(cmd, "the part is empty"))?;
    let shift = match at(p, cmd)? {
        Some(a) => [a[0] - lo[0] * scale, a[1] - lo[1] * scale, a[2] - lo[2] * scale],
        None => [0.0; 3],
    };
    let place = |v: [f64; 3]| Vec3::new(v[0] * scale + shift[0], v[1] * scale + shift[1], v[2] * scale + shift[2]);
    let pieces = split(m);
    let layer = str_param(p, "layer").filter(|l| !l.trim().is_empty()).unwrap_or(L_PARTS).to_string();
    let meshes = pieces.len();
    on_layer(s, &layer, 4, |s| {
        for (verts, faces) in &pieces {
            s.add_entity(EntityKind::PolyfaceMesh(PolyfaceMesh {
                vertices: verts.iter().map(|&i| place(m.vertices[i])).collect(),
                faces: faces.clone(),
            }))?;
        }
        Ok(())
    })?;
    let placed: Vec<Vec3> = m.vertices.iter().map(|&v| place(v)).collect();
    let fold = |f: fn(f64, f64) -> f64, init: f64| placed.iter().fold([init; 3], |a, v| [f(a[0], v.x), f(a[1], v.y), f(a[2], v.z)]);
    let (min, max) = (fold(f64::min, f64::MAX), fold(f64::max, f64::MIN));
    Ok(json!({ "triangles": m.triangles.len(), "vertices": m.vertices.len(), "meshes": meshes, "layer": layer, "bounds": [min, max] }))
}

/// The mesh cut into pieces that fit a polyface: each is the mesh vertices it uses and its faces,
/// whose indices count from 1 into that list.
fn split(m: &Mesh) -> Vec<(Vec<usize>, Vec<[i32; 4]>)> {
    let mut out = Vec::new();
    let mut local: std::collections::HashMap<usize, i32> = std::collections::HashMap::new();
    let (mut verts, mut faces): (Vec<usize>, Vec<[i32; 4]>) = (Vec::new(), Vec::new());
    for t in &m.triangles {
        if verts.len() + 3 > MAX_PER_MESH || faces.len() >= MAX_PER_MESH {
            out.push((std::mem::take(&mut verts), std::mem::take(&mut faces)));
            local.clear();
        }
        let mut f = [0i32; 4];
        for (k, &g) in t.iter().enumerate() {
            f[k] = *local.entry(g).or_insert_with(|| {
                verts.push(g);
                verts.len() as i32
            });
        }
        faces.push(f);
    }
    if !faces.is_empty() {
        out.push((verts, faces));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_part_is_split_into_meshes_that_fit_a_polyface_and_keep_every_triangle() {
        // A strip of triangles that never share corners: three new vertices each.
        let n = MAX_PER_MESH; // more triangles than one mesh can hold vertices for
        let m = Mesh {
            vertices: (0..n * 3).map(|i| [i as f64, (i % 3) as f64, 0.0]).collect(),
            triangles: (0..n).map(|i| [i * 3, i * 3 + 1, i * 3 + 2]).collect(),
        };
        let pieces = split(&m);
        assert!(pieces.len() > 1);
        assert!(pieces.iter().all(|(v, f)| v.len() <= MAX_PER_MESH && f.len() <= MAX_PER_MESH));
        assert_eq!(pieces.iter().map(|(_, f)| f.len()).sum::<usize>(), n);
        for (v, f) in &pieces {
            assert!(f.iter().all(|t| t[..3].iter().all(|&i| i >= 1 && (i as usize) <= v.len()) && t[3] == 0));
        }
    }
}

#[cfg(test)]
mod session_tests {
    use serde_json::json;

    use crate::Session;

    #[test]
    fn an_imported_part_lands_on_its_layer_with_its_lowest_corner_at_the_point_given() {
        let path = std::env::temp_dir().join(format!("pieza-{}.obj", std::process::id()));
        std::fs::write(&path, "v 0 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 0\nv 1 1 3\nf 1 2 5\nf 2 3 5\nf 3 4 5\nf 4 1 5\nf 1 4 3 2\n").unwrap();
        let mut s = Session::new();
        let r = s.execute("civil.mesh.import", &json!({ "path": path.to_string_lossy(), "at": [100, 50, 10], "scale": 2 })).unwrap();
        let d = s.doc().unwrap();
        let meshes: Vec<_> = d.model.iter().filter(|e| e.kind.type_name() == "Polyface Mesh").collect();
        assert_eq!(meshes.len(), 1);
        assert!(meshes.iter().all(|e| e.common.layer == "PIEZAS-3D"));
        assert_eq!(d.header.str("CLAYER", "0"), "0", "the current layer is put back");
        let (min, max) = (&r["bounds"][0], &r["bounds"][1]);
        assert!(min[0].as_f64().unwrap() >= 100.0 - 1e-9 && min[2].as_f64().unwrap() >= 10.0 - 1e-9);
        assert!(max[2].as_f64().unwrap() > min[2].as_f64().unwrap(), "the part has height");
        assert!(r["triangles"].as_u64().unwrap() > 4);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_file_that_is_not_a_mesh_says_why_and_draws_nothing() {
        let mut s = Session::new();
        assert!(s.execute("civil.mesh.import", &json!({ "path": "pieza.glb" })).unwrap_err().to_string().contains(".stl"));
        assert!(s.execute("civil.mesh.import", &json!({ "path": "/no/such/pieza.stl" })).is_err());
        assert!(s.execute("civil.model3d", &json!({})).unwrap_err().to_string().contains("script"));
        assert_eq!(s.doc().unwrap().model.len(), 0);
    }
}
