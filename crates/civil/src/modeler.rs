//! An external 3D modeler: a separate program that turns a modeling script into a mesh file.
//!
//! TerraCAD-GIS does not link any modeler into itself. The person installs the modeler on their own and
//! describes how to call it in `modelador-externo.json` in the settings folder ([`CONFIG_FILE`]); the
//! program then runs as a process of its own, receives the script as a file and writes an STL or OBJ
//! file that is read back with [`crate::mesh`]. Keeping it a separate program lets each side keep its
//! own licence. Nothing runs unless that file exists: a plugin or a drawing cannot name a program.
//!
//! The arguments are a list (no shell is involved), where `{script}` stands for the script file and
//! `{out}` for the mesh file to write.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::mesh::{Format, Mesh};

/// The file in the settings folder that describes the modeler.
pub const CONFIG_FILE: &str = "modelador-externo.json";
/// The largest script sent, in bytes.
pub const MAX_SCRIPT: usize = 200_000;
/// The largest mesh file read back, in bytes.
pub const MAX_MESH_BYTES: u64 = 256 * 1024 * 1024;
/// The most text kept from what the modeler prints.
pub const MAX_REPORT: usize = 4_000;
/// The longest a modeler may run, in seconds.
pub const MAX_TIMEOUT: u64 = 600;

/// How to call the external modeler.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Modeler {
    /// Shown in messages, e.g. "Sculta".
    pub name: String,
    /// The program: a full path, or a name found on the system's search path.
    pub program: String,
    /// The arguments; `{script}` and `{out}` are replaced by the two files' paths.
    pub args: Vec<String>,
    /// The mesh format the modeler writes: `stl` or `obj`.
    #[serde(default = "default_output")]
    pub output: String,
    /// Extension of the script file, without the dot.
    #[serde(default = "default_script_ext")]
    pub script_extension: String,
    /// Seconds before the modeler is stopped.
    #[serde(default = "default_timeout")]
    pub timeout_s: u64,
}

fn default_output() -> String {
    "stl".into()
}
fn default_script_ext() -> String {
    "txt".into()
}
fn default_timeout() -> u64 {
    60
}

impl Modeler {
    fn format(&self) -> Option<Format> {
        Format::from_path(&format!("x.{}", self.output))
    }

    /// What is wrong with the description, one sentence each; empty when it can be used.
    pub fn validate(&self) -> Vec<String> {
        let mut bad = Vec::new();
        if self.program.trim().is_empty() {
            bad.push("falta el programa (`program`)".to_string());
        }
        if !self.args.iter().any(|a| a.contains("{out}")) {
            bad.push("los argumentos (`args`) deben incluir {out}, el archivo que el modelador escribe".into());
        }
        if !self.args.iter().any(|a| a.contains("{script}")) {
            bad.push("los argumentos (`args`) deben incluir {script}, el archivo con las instrucciones".into());
        }
        if self.format().is_none() {
            bad.push(format!("el formato de salida «{}» no se puede leer; usa stl u obj", self.output));
        }
        if self.script_extension.is_empty() || !self.script_extension.chars().all(|c| c.is_ascii_alphanumeric()) {
            bad.push("la extensión del guion (`script_extension`) solo puede tener letras y números".into());
        }
        if self.timeout_s == 0 || self.timeout_s > MAX_TIMEOUT {
            bad.push(format!("el tiempo límite (`timeout_s`) debe estar entre 1 y {MAX_TIMEOUT} segundos"));
        }
        bad
    }

    /// The arguments with the two paths put in.
    pub fn command_args(&self, script: &Path, out: &Path) -> Vec<String> {
        let (s, o) = (script.to_string_lossy(), out.to_string_lossy());
        self.args.iter().map(|a| a.replace("{script}", &s).replace("{out}", &o)).collect()
    }
}

/// Read the modeler described in `settings_dir`: `Ok(None)` when there is no description, an error
/// when there is one that cannot be used.
pub fn load(settings_dir: &Path) -> Result<Option<Modeler>, String> {
    let file = settings_dir.join(CONFIG_FILE);
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    let m: Modeler = serde_json::from_str(&text).map_err(|e| format!("{CONFIG_FILE} no es válido: {e}"))?;
    let bad = m.validate();
    if bad.is_empty() { Ok(Some(m)) } else { Err(format!("{CONFIG_FILE}: {}", bad.join("; "))) }
}

/// What a run produced.
#[derive(Debug)]
pub struct Outcome {
    pub mesh: Mesh,
    /// What the modeler printed (cut to [`MAX_REPORT`] characters).
    pub report: String,
}

#[cfg(not(target_arch = "wasm32"))]
fn cut(text: &[u8]) -> String {
    let t = String::from_utf8_lossy(text);
    let t = t.trim();
    match t.char_indices().nth(MAX_REPORT) {
        Some((i, _)) => format!("{}…", &t[..i]),
        None => t.to_string(),
    }
}

/// A folder of its own for one run, removed when dropped.
#[cfg(not(target_arch = "wasm32"))]
struct WorkDir(std::path::PathBuf);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Run the modeler on `script` and read the mesh it writes.
#[cfg(not(target_arch = "wasm32"))]
pub fn run(m: &Modeler, script: &str) -> Result<Outcome, String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let bad = m.validate();
    if !bad.is_empty() {
        return Err(bad.join("; "));
    }
    if script.trim().is_empty() {
        return Err("el guion está vacío".into());
    }
    if script.len() > MAX_SCRIPT {
        return Err(format!("el guion pasa de {MAX_SCRIPT} bytes"));
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
    let work = WorkDir(std::env::temp_dir().join(format!("terracad-modelador-{}-{stamp}", std::process::id())));
    std::fs::create_dir_all(&work.0).map_err(|e| format!("no se pudo crear la carpeta de trabajo: {e}"))?;
    let script_file = work.0.join(format!("guion.{}", m.script_extension));
    let out_file = work.0.join(format!("pieza.{}", m.output.to_ascii_lowercase()));
    std::fs::write(&script_file, script).map_err(|e| format!("no se pudo escribir el guion: {e}"))?;

    let mut child = Command::new(&m.program)
        .args(m.command_args(&script_file, &out_file))
        .current_dir(&work.0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("no se pudo iniciar {} ({}): {e}. Revisa que esté instalado y la ruta en {CONFIG_FILE}", m.name, m.program))?;
    // Read both pipes on their own threads, so a modeler that prints a lot cannot block on a full pipe.
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(p) = pipe {
                let _ = p.take(1024 * 1024).read_to_end(&mut buf);
            }
            buf
        })
    };
    let out_t = drain(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err_t = drain(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let deadline = Instant::now() + Duration::from_secs(m.timeout_s);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{} tardó más de {} segundos y se detuvo", m.name, m.timeout_s));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(format!("{}: {e}", m.name)),
        }
    };
    let stdout = out_t.join().unwrap_or_default();
    let stderr = err_t.join().unwrap_or_default();
    if !status.success() {
        let why = if stderr.is_empty() { cut(&stdout) } else { cut(&stderr) };
        return Err(format!("{} terminó con error ({status}): {why}", m.name));
    }
    let size = std::fs::metadata(&out_file)
        .map_err(|_| format!("{} terminó sin escribir la pieza; revisa los argumentos en {CONFIG_FILE}. Mensaje: {}", m.name, cut(&stdout)))?
        .len();
    if size > MAX_MESH_BYTES {
        return Err(format!("la pieza pesa más de {} MB", MAX_MESH_BYTES / 1024 / 1024));
    }
    let bytes = std::fs::read(&out_file).map_err(|e| e.to_string())?;
    let format = m.format().ok_or("formato de salida no válido")?;
    let mesh = crate::mesh::read(&bytes, format)?;
    Ok(Outcome { mesh, report: cut(&stdout) })
}

#[cfg(target_arch = "wasm32")]
pub fn run(_: &Modeler, _: &str) -> Result<Outcome, String> {
    Err("la versión web no puede ejecutar programas; usa la aplicación de escritorio".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Modeler {
        serde_json::from_str(include_str!("../../../examples/modelador-externo/sculta.json")).unwrap()
    }

    #[test]
    fn the_example_description_is_valid() {
        let m = sample();
        assert!(m.validate().is_empty(), "{:?}", m.validate());
        let args = m.command_args(Path::new("/t/guion.txt"), Path::new("/t/pieza.stl"));
        assert!(args.iter().any(|a| a == "/t/guion.txt") && args.iter().any(|a| a == "/t/pieza.stl"), "{args:?}");
    }

    #[test]
    fn a_description_without_the_two_files_or_a_readable_output_is_refused() {
        let mut m = sample();
        m.args = vec!["eval".into()];
        m.output = "glb".into();
        m.timeout_s = 0;
        let why = m.validate().join("\n");
        for needle in ["{out}", "{script}", "glb", "timeout_s"] {
            assert!(why.contains(needle), "{needle} in {why}");
        }
    }

    #[test]
    fn no_description_means_no_modeler_and_a_broken_one_says_why() {
        let d = std::env::temp_dir().join(format!("tcg-modeler-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(load(&d), Ok(None));
        std::fs::write(d.join(CONFIG_FILE), "{\"name\":\"x\",\"program\":\"\",\"args\":[]}").unwrap();
        assert!(load(&d).unwrap_err().contains("program"));
        let _ = std::fs::remove_dir_all(d);
    }

    /// A stand-in modeler (a shell script) that copies the script, which here is already an ASCII STL,
    /// to the output file: the whole round trip without the real modeler.
    #[cfg(unix)]
    #[test]
    fn a_run_reads_back_the_mesh_the_program_writes() {
        let m = Modeler {
            name: "prueba".into(),
            program: "sh".into(),
            args: vec!["-c".into(), "cp \"$0\" \"$1\" && echo listo".into(), "{script}".into(), "{out}".into()],
            output: "stl".into(),
            script_extension: "stl".into(),
            timeout_s: 30,
        };
        let stl = "solid a\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 1\nendloop\nendfacet\nendsolid a\n";
        let got = run(&m, stl).unwrap();
        assert_eq!(got.mesh.triangles.len(), 1);
        assert!(got.report.contains("listo"));

        let failing = Modeler { args: vec!["-c".into(), "echo roto >&2; exit 3".into(), "{script}".into(), "{out}".into()], ..m.clone() };
        assert!(run(&failing, stl).unwrap_err().contains("roto"));

        let silent = Modeler { args: vec!["-c".into(), "true".into(), "{script}".into(), "{out}".into()], ..m.clone() };
        assert!(run(&silent, stl).unwrap_err().contains("sin escribir"));

        let slow = Modeler { args: vec!["-c".into(), "sleep 5".into(), "{script}".into(), "{out}".into()], timeout_s: 1, ..m };
        assert!(run(&slow, stl).unwrap_err().contains("se detuvo"));
    }
}
