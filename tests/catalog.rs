//! Exercise exactly the command resolution, UTF-8 pipes and provider names used
//! by the desktop app, including Rust's .exe resolution on Windows.
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

#[test]
fn catalog_and_source_build_speak_the_same_protocol() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("plugins");
    let mut names = vec![];
    for entry in fs::read_dir(&root).unwrap() {
        let dir = entry.unwrap().path();
        let manifest = dir.join("plugin.json");
        if !manifest.exists() {
            continue;
        }
        let m: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
        if m["group"] != "Sparrow" {
            continue;
        }
        let name = m["name"].as_str().unwrap();
        names.push(name.to_owned());
        assert_eq!(m["id"], format!("sparrow-{}", name.to_ascii_lowercase()));
        assert_eq!(m["interactive"], true);
        assert!(dir.join(m["settingsSchema"].as_str().unwrap()).is_file());
        assert_eq!(m["arguments"], json!(["--provider", name]));
        let catalog = dir.join(m["command"].as_str().unwrap());
        assert!(catalog.is_file());
        let args = m["arguments"].as_array().unwrap();
        let req = json!({"version":1,"scope":"episode","contentType":m["contentTypes"][0],
            "title":"日本語","name":"日本語 S01E02","targetDirectory":"test",
            "episodes":[{"season":1,"episode":2,"upcoming":true}]});
        for binary in [catalog.as_path(), Path::new(env!("CARGO_BIN_EXE_sparrow"))] {
            let mut child = Command::new(binary)
                .args(args.iter().map(|v| v.as_str().unwrap()))
                .current_dir(&dir)
                .env("BLACKPEARL_PLUGIN_DIR", &dir)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(req.to_string().as_bytes())
                .unwrap();
            let result = child.wait_with_output().unwrap();
            assert_eq!(result.status.code(), Some(1));
            assert!(result.stderr.is_empty());
            let reply: Value = serde_json::from_slice(&result.stdout).unwrap();
            assert_eq!(reply["success"], false);
            assert!(
                reply["message"].as_str().unwrap().contains("No aired"),
                "{name} {reply}"
            );
        }
    }
    names.sort();
    assert_eq!(names, ["EZTV", "SubsPlease", "TheRARBG", "TokyoToshokan"]);
}
