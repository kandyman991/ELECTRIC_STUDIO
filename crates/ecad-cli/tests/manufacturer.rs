#![allow(clippy::unwrap_used)] // test-only file

use std::path::Path;
use std::process::Command;

const XML: &str = include_str!("../../ecad-exchange/tests/fixtures/manufacturer/bmecat.xml");
const JSON: &str = include_str!("../../ecad-exchange/tests/fixtures/manufacturer/xchange.json");

fn run(dir: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_ecad")).current_dir(dir).args(args).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn cli_conditionally_applies_both_manufacturer_formats_and_persists_reports() {
    if !ecad_exchange::worker::supported() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    for (name, data) in [("catalogue.XML", XML), ("catalogue.JSON", JSON)] {
        std::fs::write(dir.path().join(name), data).unwrap();
    }
    run(dir.path(), &["library", "create", "parts", "Example library"]);
    for (file, source, added) in [("catalogue.XML", "XML feed", 2), ("catalogue.JSON", "JSON feed", 0)] {
        let args = ["library", "import", "parts", file, "--source", source, "--json"];
        let preview: serde_json::Value = serde_json::from_str(&run(dir.path(), &args)).unwrap();
        assert_eq!(preview["report"]["added"], added);
        assert!(preview["open_conflicts"].as_array().unwrap().is_empty());
        let hash = preview["plan"].as_str().unwrap();
        let mut args = args.to_vec();
        args.extend(["--apply", "--expect", hash]);
        run(dir.path(), &args);
    }
    let library = ecad_project::library::open(&dir.path().join("parts")).unwrap();
    assert_eq!(library.manifest.reports.len(), 2);
    assert_eq!(library.catalogue.products.len(), 2);
    assert!(library.catalogue.products.values().any(|product| product.number == "00017"));
}
