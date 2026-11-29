//! `ecad-table-worker`: the contained workbook worker alone (M9, F04). Started by Electric
//! Studio's programs, never by hand; it serves one request and exits.

fn main() {
    std::process::exit(ecad_exchange::worker::serve_if_asked().unwrap_or(2));
}
