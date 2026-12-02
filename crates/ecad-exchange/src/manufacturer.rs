//! Structured catalogue adapters. Both emit M9 candidates, and keep source-only data in
//! unknown specs. Only the contained table worker calls the parsers in production.

mod bmecat;
mod etim;
mod xchange;

use crate::products::Format;
use ecad_model::catalogue::{Candidate, Parsed, Rejected};
use ecad_model::product::{Spec, normalise_maker};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const MAX_RECORDS: usize = 50_000;
pub(super) const MAX_REPLY: u64 = 192 << 20;
const MAX_DEPTH: usize = 48;
const MAX_FIELD: usize = 64 << 10;
const MAX_PROPERTIES: usize = 1024;
const MAX_RECORD_TEXT: usize = 2 << 20;
const MAX_IDENTIFIER: usize = 256;

pub(super) fn parse(bytes: &[u8], format: Format) -> Result<Parsed, String> {
    let mut parsed = match format {
        Format::Bmecat => bmecat::parse(bytes),
        Format::XChange => xchange::parse(bytes),
        _ => return Err("not a manufacturer catalogue".into()),
    }?;
    // Refuse every row involved in an ambiguous duplicate, independent of file order.
    let mut first = BTreeMap::new();
    let mut duplicates = BTreeSet::new();
    for row in &parsed.candidates {
        let key = (normalise_maker(&row.manufacturer), row.number());
        if let Some(other) = first.insert(key, row.row) {
            duplicates.extend([row.row, other]);
        }
    }
    parsed.candidates.retain(|row| {
        if duplicates.contains(&row.row) {
            parsed.rejected.push(Rejected { row: row.row, why: "duplicate manufacturer and order number".into() });
            false
        } else {
            true
        }
    });
    parsed.rejected.sort_by_key(|r| r.row);
    check(&parsed)?;
    Ok(parsed)
}

fn begin(notes: Vec<String>) -> Parsed {
    Parsed { manufacturer_catalogue: true, notes, ..Parsed::default() }
}

fn push(parsed: &mut Parsed, make: impl FnOnce(usize) -> Result<Candidate, String>) -> Result<(), String> {
    let row = parsed.rows_read + 1;
    if row > MAX_RECORDS {
        return Err(format!("catalogue exceeds {MAX_RECORDS} products; ask for a smaller full export"));
    }
    parsed.rows_read = row;
    match make(row) {
        Ok(mut c) => {
            if !record_fits(&c) {
                parsed
                    .rejected
                    .push(Rejected { row, why: "product exceeds the source property count or text limit".into() });
                return Ok(());
            }
            let raw_count = c.fields.keys().filter(|key| key.starts_with("spec/catalogue/")).count();
            let features = c.fields.keys().filter(|key| key.starts_with("spec/catalogue/feature/")).count();
            let mapped = c
                .fields
                .keys()
                .filter(|key| {
                    matches!(key.as_str(), "mounting" | "width" | "height" | "depth")
                        || (key.starts_with("spec/") && !key.starts_with("spec/catalogue/"))
                })
                .count();
            c.unparsed.push(format!(
                "{} unmapped ETIM feature keys, {mapped} mapped engineering fields, {} other source properties preserved",
                features.saturating_sub(mapped),
                raw_count.saturating_sub(features),
            ));
            parsed.candidates.push(c);
        }
        Err(why) => parsed.rejected.push(Rejected { row, why }),
    }
    Ok(())
}

fn identifier(value: &str) -> bool {
    !value.is_empty() && value.len() <= MAX_IDENTIFIER && value == value.trim() && !value.chars().any(char::is_control)
}

fn candidate(row: usize, maker: &str, number: &str, description: Option<&str>) -> Result<Candidate, String> {
    if !identifier(maker) || !identifier(number) {
        return Err(
            "an explicit manufacturer name and manufacturer order number are required; check spaces and length".into(),
        );
    }
    let mut c = Candidate { row, manufacturer: maker.into(), ..Candidate::default() };
    c.fields.insert("number".into(), json!(number));
    if let Some(d) = description.filter(|d| !d.trim().is_empty() && !d.chars().any(char::is_control)) {
        c.fields.insert("description".into(), json!(d));
    }
    Ok(c)
}

fn raw(c: &mut Candidate, name: String, data: &Value) -> Result<(), String> {
    let mut raw = data.to_string();
    // JSON leaves C1 code points unescaped. Keep them recoverable in the source value
    // without putting literal control characters into library text or terminal output.
    if raw.chars().any(char::is_control) {
        use std::fmt::Write as _;
        let mut escaped = String::new();
        for ch in raw.chars() {
            if ch.is_control() {
                write!(escaped, "\\u{:04x}", u32::from(ch)).map_err(|e| e.to_string())?;
            } else {
                escaped.push(ch);
            }
        }
        raw = escaped;
    }
    if raw.len() > MAX_FIELD || !identifier(&name) {
        return Err("source property exceeds the catalogue field limit".into());
    }
    let key = format!("spec/{name}");
    if c.fields.insert(key, json!(Spec { name, unknown: true, raw, value: None })).is_some() {
        return Err("duplicate source property key".into());
    }
    Ok(())
}

/// Validate the bounds and contract at both sides of the worker boundary. A worker cannot
/// supply aliases, relations, assets, verification records or any other authoritative fields.
pub(super) fn check(parsed: &Parsed) -> Result<(), String> {
    if !parsed.manufacturer_catalogue
        || parsed.rows_read == 0
        || parsed.rows_read > MAX_RECORDS
        || parsed.candidates.len() + parsed.rejected.len() != parsed.rows_read
        || parsed.notes.len() > 16
        || parsed.notes.iter().any(|s| s.len() > MAX_FIELD)
        || !parsed.columns.is_empty()
        || parsed.sheet.is_some()
        || parsed.header_row != 0
    {
        return Err("empty catalogue or out-of-bounds catalogue reply".into());
    }
    let mut seen = BTreeSet::new();
    let mut identities = BTreeSet::new();
    for r in &parsed.rejected {
        if !(1..=parsed.rows_read).contains(&r.row) || !seen.insert(r.row) || r.why.len() > MAX_FIELD {
            return Err("invalid rejected catalogue row".into());
        }
    }
    for c in &parsed.candidates {
        let valid = (1..=parsed.rows_read).contains(&c.row)
            && seen.insert(c.row)
            && identifier(&c.manufacturer)
            && identities.insert((normalise_maker(&c.manufacturer), c.number()))
            && c.fields.get("number").and_then(Value::as_str).is_some_and(identifier)
            && c.source_key.is_empty()
            && c.old_numbers.is_empty()
            && c.order_numbers.is_empty()
            && c.unparsed.len() <= 1
            && c.unparsed.iter().all(|s| s.len() <= 256)
            && c.notes.is_empty()
            && record_fits(c)
            && c.fields.iter().all(|(k, v)| match k.as_str() {
                "number" | "description" => {
                    v.as_str().is_some_and(|s| s.len() <= MAX_FIELD && !s.chars().any(char::is_control))
                }
                "width" | "height" | "depth" => v.as_f64().is_some_and(|n| n.is_finite() && n > 0.0),
                "mounting" => *v == json!(ecad_model::product::Mounting::Other("DIN rail".into())),
                _ => k.strip_prefix("spec/").is_some_and(|name| valid_spec(name, v)),
            });
        if !valid {
            return Err(format!("invalid or out-of-bounds catalogue row {}", c.row));
        }
    }
    Ok(())
}

fn record_fits(c: &Candidate) -> bool {
    c.fields.len() <= MAX_PROPERTIES
        && c.fields
            .values()
            .map(|value| value.as_str().or_else(|| value.get("raw").and_then(Value::as_str)).map_or(0, str::len))
            .sum::<usize>()
            <= MAX_RECORD_TEXT
}

fn valid_spec(name: &str, spec: &Value) -> bool {
    let Ok(spec) = serde_json::from_value::<Spec>(spec.clone()) else { return false };
    name == spec.name
        && identifier(name)
        && spec.raw.len() <= MAX_FIELD
        && !spec.raw.chars().any(char::is_control)
        && if spec.unknown {
            spec.value.is_none() && name.starts_with("catalogue/")
        } else {
            // Admit only the typed fields produced by the reviewed adapters,
            // not the entire (much broader) canonical specification vocabulary.
            use ecad_model::product::SpecValue;
            match (name, spec.value) {
                ("rated_current", Some(SpecValue::Quantity { value, unit })) => {
                    unit == "A" && value.is_finite() && value > 0.0
                }
                ("rated_voltage", Some(SpecValue::Quantity { value, unit })) => {
                    unit == "V" && value.is_finite() && value > 0.0
                }
                ("power", Some(SpecValue::Quantity { value, unit })) => {
                    unit == "kW" && value.is_finite() && value > 0.0
                }
                ("frequency", Some(SpecValue::Quantity { value, unit })) => {
                    unit == "Hz" && matches!(value, 50.0 | 60.0)
                }
                ("poles" | "nc_contacts", Some(SpecValue::Quantity { value, unit })) => {
                    unit == "1"
                        && value.is_finite()
                        && value.fract() == 0.0
                        && if name == "poles" { value > 0.0 } else { value >= 0.0 }
                }
                ("ip_rating", Some(SpecValue::Text { text })) => {
                    matches!(text.as_str(), "IP20" | "IP2X" | "IP44" | "IP54" | "IP55" | "IP65" | "IP66" | "IP67")
                }
                ("contact", Some(SpecValue::Text { text })) => matches!(text.as_str(), "NC" | "NO"),
                _ => false,
            }
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = include_str!("../tests/fixtures/manufacturer/bmecat.xml");
    const JSON: &str = include_str!("../tests/fixtures/manufacturer/xchange.json");

    fn read(text: &str, format: Format) -> Parsed {
        parse(text.as_bytes(), format).unwrap()
    }

    #[test]
    fn supported_formats_keep_exact_identities_and_map_only_established_values() {
        for (text, format) in [(XML, Format::Bmecat), (JSON, Format::XChange)] {
            let parsed = read(text, format);
            assert!(parsed.rejected.is_empty(), "{:?}", parsed.rejected);
            let row = &parsed.candidates[0];
            assert_eq!(row.manufacturer, "Demo Manufacturer");
            assert_eq!(row.number(), "00017");
            assert_eq!(row.fields["description"], "Example breaker");
            assert!(row.order_numbers.is_empty() && row.source_key.is_empty());
            assert_eq!(row.fields["spec/rated_current"]["value"], json!({"type":"quantity","unit":"A","value":16.0}));
            assert_eq!(row.fields["spec/rated_voltage"]["value"]["unit"], "V");
            assert_eq!(row.fields["spec/poles"]["value"]["value"], 2.0);
            assert_eq!(row.fields["spec/ip_rating"]["value"]["text"], "IP20");
            let source_format = if format == Format::Bmecat { "bmecat" } else { "xchange" };
            let range = &row.fields[&format!("spec/catalogue/feature/{source_format}/10.0/EC000042/EF000416")];
            assert!(range["raw"].as_str().unwrap().contains("60"));
            assert!(!row.fields.contains_key("spec/frequency"));
            assert!(!row.fields.contains_key("depth"));
            assert!(!row.fields.contains_key("relations"));
            assert!(!row.fields.contains_key("assets"));
            assert!(!row.unparsed.is_empty());
        }
        let xml = read(XML, Format::Bmecat);
        let x = &xml.candidates[0];
        assert!(x.fields["spec/catalogue/bmecat/supplier"]["raw"].as_str().unwrap().contains("Demo Distributor"));
        assert!(x.fields["spec/catalogue/bmecat/product/PRODUCT_REFERENCE"]["raw"].as_str().unwrap().contains("D-101"));
        let json = read(JSON, Format::XChange);
        let x = &json.candidates[0];
        let trade = x.fields["spec/catalogue/xchange/TradeItem"]["raw"].as_str().unwrap();
        assert!(trade.contains("00092") && trade.contains("09876543210012"));
        assert!(
            x.fields["spec/catalogue/xchange/ProductAttachments"]["raw"].as_str().unwrap().contains("datasheet.pdf")
        );
    }

    #[test]
    fn qualified_duplicate_ambiguous_and_unknown_units_stay_unmapped() {
        let variants = [
            XML.replace("EU570459", "EU999999"),
            XML.replace("<FUNIT>EU570459</FUNIT>", "<FUNIT/>"),
            XML.replace("<FVALUE>16</FVALUE>", "<FVALUE>16</FVALUE><FVALUE_DETAILS>at 400 V</FVALUE_DETAILS>"),
            XML.replace("<FVALUE>16</FVALUE>", "<FVALUE>15</FVALUE><FVALUE>16</FVALUE>"),
            XML.replace(
                "<FUNIT>EU570459</FUNIT></FEATURE>",
                "</FEATURE><FEATURE><FNAME>EF000227</FNAME><FVALUE>17</FVALUE></FEATURE>",
            ),
            XML.replace("ETIM-10.0", "ETIM-9.0"),
        ];
        for xml in variants {
            let parsed = read(&xml, Format::Bmecat);
            assert!(!parsed.candidates[0].fields.contains_key("spec/rated_current"));
        }
        for j in [
            JSON.replace("\"EtimClassVersion\": 9", "\"EtimClassVersion\": 8"),
            JSON.replace("\"EtimValueNumeric\":\"16\"", "\"EtimValueCode\":\"16\""),
            JSON.replace(
                "\"EtimValueNumeric\":\"16\"",
                "\"EtimValueNumeric\":\"16\",\"EtimValueDetails\":[{\"EtimValueDetails\":\"at 400 V\"}]",
            ),
        ] {
            let parsed = read(&j, Format::XChange);
            assert!(!parsed.candidates[0].fields.contains_key("spec/rated_current"));
        }
    }

    #[test]
    fn document_refusals_cover_versions_dtd_malformed_records_and_limits() {
        let cases = [
            (XML.replace("version=\"2005\"", "version=\"1.2\""), Format::Bmecat, "version"),
            (XML.replace("/bmecat/50", "/bmecat/51"), Format::Bmecat, "namespace"),
            (XML.replace("T_NEW_PRODUCTDATA", "T_UPDATE_PRODUCTS"), Format::Bmecat, "full export"),
            (XML.replace("<BMECAT", "<!DOCTYPE BMECAT SYSTEM \"file:///never-read\"><BMECAT"), Format::Bmecat, "DTD"),
            (XML.replace("<BMECAT", "<!DOCTYPE BMECAT><BMECAT"), Format::Bmecat, "DTD"),
            (XML.replace("</BMECAT>", ""), Format::Bmecat, "invalid"),
            (
                XML.replace(
                    "</PRODUCT>",
                    &format!("{}x{}</PRODUCT>", "<n>".repeat(MAX_DEPTH), "</n>".repeat(MAX_DEPTH)),
                ),
                Format::Bmecat,
                "depth",
            ),
            (JSON.replace("\"2.0\"", "\"1.1\""), Format::XChange, "SchemaVersion"),
            (JSON.replace("\"FULL\"", "\"CHANGE\""), Format::XChange, "FULL"),
            (
                JSON.replace("\"ManufacturerName\":", "\"ManufacturerName\":\"duplicate\",\"ManufacturerName\":"),
                Format::XChange,
                "duplicate",
            ),
            (JSON.replace("\"00017\"", "\"00017"), Format::XChange, "invalid"),
            (format!("{}{}", "[".repeat(MAX_DEPTH + 3), "]".repeat(MAX_DEPTH + 3)), Format::XChange, "depth"),
            (JSON.replace("Interruttore", &"x".repeat(MAX_FIELD + 1)), Format::XChange, "field length"),
        ];
        for (input, format, want) in cases {
            let why = parse(input.as_bytes(), format).unwrap_err();
            assert!(why.contains(want), "{want}: {why}");
        }
    }

    #[test]
    fn duplicate_trade_identifiers_and_maker_numbers_cannot_claim_a_product() {
        for text in [
            XML.replace("D-101", "D-100"),
            XML.replace("00018", "00017").replace("Second Manufacturer", "Demo Manufacturer"),
        ] {
            let parsed = read(&text, Format::Bmecat);
            assert!(parsed.candidates.is_empty());
            assert_eq!(parsed.rejected.len(), 2);
        }
        let mut j: Value = serde_json::from_str(JSON).unwrap();
        let p = j.pointer_mut("/Supplier/0/Product/0").unwrap();
        let items = p["TradeItem"].as_array_mut().unwrap();
        items.push(items[0].clone());
        let parsed = parse(j.to_string().as_bytes(), Format::XChange).unwrap();
        assert!(parsed.candidates.is_empty());
        assert_eq!(parsed.rejected.len(), 1);
    }

    #[test]
    fn contradictory_dynamic_metadata_and_qualified_xml_stay_source_only() {
        let xml = XML.replace(
            "<PRODUCT_REFERENCE",
            "<USER_DEFINED_EXTENSIONS><UDX.EDXF.PRODUCT_ETIM_DYNAMIC><UDX.EDXF.PRODUCT_ETIM_RELEASE_DATE>2025-01-01</UDX.EDXF.PRODUCT_ETIM_RELEASE_DATE></UDX.EDXF.PRODUCT_ETIM_DYNAMIC></USER_DEFINED_EXTENSIONS><PRODUCT_REFERENCE",
        );
        let parsed = read(&xml, Format::Bmecat);
        let row = &parsed.candidates[0];
        assert!(!row.fields.contains_key("spec/rated_current"));
        assert!(!row.fields.contains_key("spec/rated_voltage"));
        assert!(row.fields.contains_key("spec/catalogue/bmecat/product/USER_DEFINED_EXTENSIONS"));
        for xml in [
            XML.replace("<FEATURE><FNAME>EF000227", "<FEATURE qualifier=\"conditional\"><FNAME>EF000227"),
            XML.replace("<PRODUCT_FEATURES>", "<PRODUCT_FEATURES qualifier=\"conditional\">"),
            XML.replace("<REFERENCE_FEATURE_SYSTEM_NAME>", "<REFERENCE_FEATURE_SYSTEM_NAME qualifier=\"conditional\">"),
        ] {
            let parsed = read(&xml, Format::Bmecat);
            let row = &parsed.candidates[0];
            assert!(!row.fields.contains_key("spec/rated_current"));
            assert!(row.fields.iter().any(|(key, value)| key.starts_with("spec/catalogue/")
                && value["raw"].as_str().is_some_and(|s| s.contains("conditional"))));
        }
    }

    #[test]
    fn untrusted_worker_reply_rejects_non_adapter_fields_and_duplicate_identity() {
        let parsed = read(XML, Format::Bmecat);
        let mut bad = parsed.clone();
        bad.candidates[0].fields.insert(
            "spec/role".into(),
            json!({
                "name":"role","raw":"safety","unknown":false,"value":{"type":"text","text":"safety"}
            }),
        );
        assert!(check(&bad).is_err());
        let mut bad = parsed.clone();
        bad.candidates[0].fields.insert(
            "spec/poles".into(),
            json!({
                "name":"poles","raw":"1.5","unknown":false,"value":{"type":"quantity","value":1.5,"unit":"1"}
            }),
        );
        assert!(check(&bad).is_err());
        let mut bad = parsed;
        bad.candidates[1].manufacturer = bad.candidates[0].manufacturer.clone();
        let number = bad.candidates[0].fields["number"].clone();
        bad.candidates[1].fields.insert("number".into(), number);
        assert!(check(&bad).is_err());
    }

    #[test]
    fn declared_windows_1252_is_used_and_unknown_encodings_are_refused() {
        let input = XML.replace("UTF-8", "CP1252").replace("Interruttore", "CAFEREPLACE");
        let mut bytes = input.into_bytes();
        let offset = bytes.windows(11).position(|w| w == b"CAFEREPLACE").unwrap();
        bytes.splice(offset..offset + 11, [b'C', b'a', b'f', 0xe9]);
        let parsed = parse(&bytes, Format::Bmecat).unwrap();
        assert!(parsed.notes[0].contains("Windows-1252"));
        let description = &parsed.candidates[0].fields["spec/catalogue/bmecat/details/DESCRIPTION_SHORT"];
        assert!(description["raw"].as_str().unwrap().contains("Café"));
        assert!(parse(XML.replace("UTF-8", "UTF-16").as_bytes(), Format::Bmecat).unwrap_err().contains("encoding"));
    }
}
