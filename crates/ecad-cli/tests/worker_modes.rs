//! Diagnostics: which Windows containment modes start the real worker (scratch only).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[cfg(windows)]
#[test]
fn windows_modes() {
    use std::io::{Read, Write};
    for program in [env!("CARGO_BIN_EXE_ecad"), env!("CARGO_BIN_EXE_ecad-table-worker")] {
        let program: std::path::PathBuf = program.into();
        for (lpac, ui) in [(true, true), (true, false), (false, true), (false, false)] {
            let o = ecad_isolation::Options {
                limits: ecad_isolation::MAX_LIMITS,
                fail_verification_for_test: false,
                windows_mode_for_test: Some((lpac, ui)),
            };
            let args = vec!["--table-worker".to_owned(), "--misbehave=garbage".to_owned()];
            match ecad_isolation::spawn(&program, &args, &o) {
                Err(e) => eprintln!("lpac={lpac} ui={ui}: spawn failed: {e}"),
                Ok(mut s) => {
                    let _ = s.stdin.write_all(b"x");
                    drop(s.stdin);
                    let mut out = Vec::new();
                    let _ = s.stdout.read_to_end(&mut out);
                    let exit = s.process.kill(std::time::Duration::from_secs(5));
                    eprintln!(
                        "{} lpac={lpac} ui={ui}: {exit:?} output {:?}",
                        program.display(),
                        String::from_utf8_lossy(&out)
                    );
                }
            }
        }
    }
}
