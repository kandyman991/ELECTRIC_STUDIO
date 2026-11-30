//! The contained workbook worker for the acceptance tests (M9, F04): the same worker the
//! programs start ([`ecad_exchange::worker`]), so tests parse workbooks the production way,
//! never in-process.

fn main() {
    std::process::exit(ecad_exchange::worker::serve_if_asked().unwrap_or(2));
}
