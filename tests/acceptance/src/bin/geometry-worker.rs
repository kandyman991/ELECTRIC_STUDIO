//! The contained DXF/SVG import worker for the acceptance tests (C2): the same worker the
//! programs start ([`ecad_view::worker`], `--geometry-worker`), so imports are read the
//! production way, contained, never in-process.

fn main() {
    std::process::exit(ecad_view::worker::serve_if_asked().unwrap_or(2));
}
