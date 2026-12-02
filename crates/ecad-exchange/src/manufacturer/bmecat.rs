use super::{MAX_DEPTH, MAX_FIELD, begin, candidate, etim::Technical, identifier, push, raw};
use ecad_model::catalogue::{Candidate, Parsed};
use roxmltree::{Document, Node, ParsingOptions};
use serde_json::{Map, Value, json};
use std::borrow::Cow;
use std::collections::BTreeMap;

type Element<'a> = Node<'a, 'a>;

const ETIM_4: &str = "https://www.etim-international.com/bmecat/40";
const ETIM_5: &str = "https://www.etim-international.com/bmecat/50";
const BME_2005: &str = "http://www.bmecat.org/bmecat/2005";
const BME_2005_FD: &str = "http://www.bmecat.org/bmecat/2005fd";

pub(super) fn parse(bytes: &[u8]) -> Result<Parsed, String> {
    let (xml, encoding) = decode(bytes)?;
    // roxmltree's DTD-disabled mode still accepts an empty DOCTYPE. Refuse it too.
    if xml.contains("<!DOCTYPE") {
        return Err("DTD and entity declarations are forbidden in BMEcat".into());
    }
    let doc =
        Document::parse_with_options(&xml, ParsingOptions { nodes_limit: 5_000_000, ..ParsingOptions::default() })
            .map_err(|e| format!("invalid BMEcat XML: {e}"))?;
    let root = doc.root_element();
    let version = root.attribute("version").unwrap_or("(missing)");
    if root.tag_name().name() != "BMECAT" || version != "2005" {
        return Err(format!("unsupported BMEcat root or version {version:?}; export BMECAT version 2005"));
    }
    let profile = match root.tag_name().namespace() {
        Some(ETIM_4) => "ETIM BMEcat 4.0",
        Some(ETIM_5) => "ETIM BMEcat 5.0",
        Some(BME_2005 | BME_2005_FD) | None => "BMEcat 2005",
        _ => return Err("unsupported BMEcat namespace; export BMEcat 2005 or ETIM BMEcat 4.0/5.0".into()),
    };
    for node in root.descendants() {
        if node.ancestors().take(MAX_DEPTH + 2).count() > MAX_DEPTH + 1
            || node.text().is_some_and(|s| s.len() > MAX_FIELD)
            || node.attributes().any(|a| a.value().len() > MAX_FIELD || a.name().len() > 256)
        {
            return Err("BMEcat exceeds the element depth or field length limit".into());
        }
    }
    let header = one(root, "HEADER")?.ok_or("BMEcat requires HEADER")?;
    let catalogue = one(header, "CATALOG")?.ok_or("BMEcat requires HEADER/CATALOG")?;
    let supplier = one(header, "SUPPLIER")?.ok_or("BMEcat requires HEADER/SUPPLIER")?;
    let supplier_name =
        leaf(supplier, "SUPPLIER_NAME")?.filter(|s| identifier(s)).ok_or("BMEcat requires SUPPLIER_NAME")?;
    let namespaces = root.tag_name().namespace();
    let mut transactions = root.children().filter(|n| n.is_element() && *n != header);
    let transaction = transactions
        .next()
        .filter(|n| {
            n.tag_name().namespace() == namespaces
                && matches!(n.tag_name().name(), "T_NEW_CATALOG" | "T_NEW_PRODUCTDATA")
        })
        .filter(|_| transactions.next().is_none())
        .ok_or("BMEcat requires a single T_NEW_CATALOG or T_NEW_PRODUCTDATA; request a full export")?;
    if transaction.tag_name().name() == "T_NEW_PRODUCTDATA" && namespaces != Some(ETIM_5) {
        return Err("T_NEW_PRODUCTDATA requires the ETIM BMEcat 5.0 namespace".into());
    }
    let extensions = one(header, "USER_DEFINED_EXTENSIONS")?;
    let guideline = extensions.map(|n| leaf(n, "UDX.EDXF.VERSION")).transpose()?.flatten();
    if let Some(v) = guideline {
        let supported = match namespaces {
            Some(ETIM_4) => matches!(v, "4.0" | "4.0.1" | "4.0.2" | "4.0.3"),
            Some(ETIM_5) => matches!(v, "5.0" | "5.0.1" | "5.0.2"),
            _ => false,
        };
        if !supported {
            return Err("unsupported BMEcat guideline version or namespace mismatch; export ETIM 4.0/5.0".into());
        }
    }
    let default_language = children(catalogue, "LANGUAGE")
        .find(|n| n.attribute("default") == Some("true"))
        .or_else(|| children(catalogue, "LANGUAGE").next())
        .and_then(|n| n.text());
    let mut supplier_data = Map::new();
    for tag in ["SUPPLIER_NAME", "SUPPLIER_ID"] {
        insert_xml(&mut supplier_data, supplier, tag);
    }
    let supplier_data = Value::Object(supplier_data);
    let media_root = packed(catalogue, "MIME_ROOT");
    let languages = packed(catalogue, "LANGUAGE");
    let mut notes = vec![format!(
        "{profile}, XML 2005 ({encoding}), guideline {}, catalogue {:?}, edition {:?}",
        guideline.unwrap_or("not declared"),
        leaf(catalogue, "CATALOG_ID")?.unwrap_or(""),
        leaf(catalogue, "CATALOG_VERSION")?.unwrap_or("")
    )];
    if encoding == "Windows-1252" {
        let undefined = bytes.iter().filter(|b| matches!(**b, 0x81 | 0x8d | 0x8f | 0x90 | 0x9d)).count();
        if undefined > 0 {
            notes.push(format!(
                "{undefined} bytes undefined in Windows-1252 kept as escaped control codes in source values"
            ));
        }
    }
    if leaf(catalogue, "CATALOG_ID")?.is_none_or(str::is_empty)
        || leaf(catalogue, "CATALOG_VERSION")?.is_none_or(str::is_empty)
    {
        notes.push("catalogue ID or edition absent; the file hash identifies this source document".into());
    }
    if transaction
        .children()
        .any(|n| n.is_element() && (n.tag_name().name() != "PRODUCT" || n.tag_name().namespace() != namespaces))
    {
        return Err("unexpected element in BMEcat transaction".into());
    }
    let mut parsed = begin(notes);
    let mut pids = BTreeMap::<&str, Vec<usize>>::new();
    for p in children(transaction, "PRODUCT") {
        let row = parsed.rows_read + 1;
        if let Ok(Some(pid)) = leaf(p, "SUPPLIER_PID") {
            pids.entry(pid).or_default().push(row);
        }
        push(&mut parsed, |row| product(p, row, &supplier_data, &media_root, &languages, default_language))?;
    }
    let duplicate_rows: std::collections::BTreeSet<_> =
        pids.into_values().filter(|rows| rows.len() > 1).flatten().collect();
    parsed.candidates.retain(|c| {
        if duplicate_rows.contains(&c.row) {
            parsed.rejected.push(ecad_model::catalogue::Rejected {
                row: c.row,
                why: format!("duplicate supplier article number ({supplier_name})"),
            });
            false
        } else {
            true
        }
    });
    Ok(parsed)
}

fn decode(bytes: &[u8]) -> Result<(Cow<'_, str>, &'static str), String> {
    let utf8_bom = bytes.starts_with(b"\xef\xbb\xbf");
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if bytes.starts_with(b"\xff\xfe") || bytes.starts_with(b"\xfe\xff") || bytes.contains(&0) {
        return Err("unsupported BMEcat encoding; export UTF-8 XML".into());
    }
    let declaration = if bytes.starts_with(b"<?xml") && bytes.get(5).is_some_and(u8::is_ascii_whitespace) {
        let start = &bytes[..bytes.len().min(1024)];
        let end = start.windows(2).position(|w| w == b"?>").ok_or("invalid or oversized BMEcat XML declaration")?;
        std::str::from_utf8(&start[..end]).map_err(|_| "invalid BMEcat XML declaration")?
    } else {
        ""
    };
    let encoding = declaration
        .split_once("encoding")
        .map(|(_, rest)| {
            let value = rest.trim_start().strip_prefix('=').ok_or("invalid BMEcat encoding declaration")?.trim_start();
            let quote = value
                .chars()
                .next()
                .filter(|c| matches!(c, '\'' | '"'))
                .ok_or("invalid BMEcat encoding declaration")?;
            value[1..].split_once(quote).map(|(name, _)| name).ok_or("invalid BMEcat encoding declaration")
        })
        .transpose()?
        .unwrap_or("UTF-8");
    match encoding.to_ascii_lowercase().as_str() {
        "utf-8" => std::str::from_utf8(bytes)
            .map(|s| (Cow::Borrowed(s), "UTF-8"))
            .map_err(|_| "invalid UTF-8 in BMEcat; check the file's encoding declaration".into()),
        _ if utf8_bom => Err("UTF-8 BOM disagrees with the BMEcat encoding declaration".into()),
        "cp1252" | "windows-1252" => {
            Ok((Cow::Owned(bytes.iter().map(|b| crate::csv::windows_1252(*b)).collect()), "Windows-1252"))
        }
        "iso-8859-1" => Ok((Cow::Owned(bytes.iter().map(|b| char::from(*b)).collect()), "ISO-8859-1")),
        _ => Err("unsupported BMEcat encoding; export UTF-8 XML".into()),
    }
}

fn product(
    node: Element<'_>,
    row: usize,
    supplier: &Value,
    media_root: &Option<Value>,
    languages: &Option<Value>,
    language: Option<&str>,
) -> Result<Candidate, String> {
    if node.attribute("mode").is_some_and(|m| m != "new") {
        return Err("unsupported product mode; request a full export".into());
    }
    let pid = leaf(node, "SUPPLIER_PID")?.filter(|s| identifier(s)).ok_or("missing or invalid SUPPLIER_PID")?;
    let details = one(node, "PRODUCT_DETAILS")?.ok_or("missing PRODUCT_DETAILS")?;
    let manufacturer = leaf(details, "MANUFACTURER_NAME")?.unwrap_or_default();
    let number = leaf(details, "MANUFACTURER_PID")?.unwrap_or_default();
    let description = children(details, "DESCRIPTION_SHORT")
        .find(|n| n.attribute("lang").is_none_or(|l| Some(l) == language))
        .or_else(|| children(details, "DESCRIPTION_SHORT").next())
        .and_then(|n| n.text());
    let mut c = candidate(row, manufacturer, number, description)?;
    raw(&mut c, "catalogue/bmecat/supplier".into(), &json!({"identity": supplier, "articleNumber": pid}))?;
    if let Some(v) = media_root {
        raw(&mut c, "catalogue/bmecat/mediaRoot".into(), v)?;
    }
    if let Some(v) = languages {
        raw(&mut c, "catalogue/bmecat/languages".into(), v)?;
    }
    store_groups(&mut c, details, "details", &[])?;
    store_groups(&mut c, node, "product", &["PRODUCT_DETAILS", "PRODUCT_FEATURES", "SUPPLIER_PID"])?;

    // Even a contradictory static release label must not make a dynamic
    // classification authoritative. Keep the original data for review.
    let dynamic = node.descendants().any(|n| {
        n.is_element()
            && matches!(n.tag_name().name(), "UDX.EDXF.PRODUCT_ETIM_DYNAMIC" | "UDX.EDXF.PRODUCT_ETIM_RELEASE_DATE")
    });
    let mut technical = Technical::new("bmecat");
    let mut classifications = Vec::new();
    for group in children(node, "PRODUCT_FEATURES") {
        let system = leaf(group, "REFERENCE_FEATURE_SYSTEM_NAME")?.unwrap_or_default();
        let class = leaf(group, "REFERENCE_FEATURE_GROUP_ID")?.unwrap_or_default();
        if let Some(release) = system.strip_prefix("ETIM-") {
            let context: Vec<_> = group
                .children()
                .filter(Node::is_element)
                .filter(|n| {
                    n.tag_name().name() != "FEATURE" || n.tag_name().namespace() != group.tag_name().namespace()
                })
                .map(|n| {
                    let name = n
                        .tag_name()
                        .namespace()
                        .filter(|ns| Some(*ns) != group.tag_name().namespace())
                        .map_or_else(|| n.tag_name().name().into(), |ns| format!("{{{ns}}}{}", n.tag_name().name()));
                    Value::Array(vec![Value::String(name), xml_value(n)])
                })
                .collect();
            let mut classification = json!({"system": system, "class": class, "context": context});
            if group.attributes().len() != 0 {
                let attributes: BTreeMap<_, _> = group
                    .attributes()
                    .map(|a| {
                        (a.namespace().map_or_else(|| a.name().into(), |ns| format!("{{{ns}}}{}", a.name())), a.value())
                    })
                    .collect();
                classification["attributes"] = json!(attributes);
            }
            classifications.push(classification);
            let qualified_identity = group.children().filter(Node::is_element).any(|n| {
                matches!(n.tag_name().name(), "REFERENCE_FEATURE_SYSTEM_NAME" | "REFERENCE_FEATURE_GROUP_ID")
                    && n.attributes().len() != 0
            });
            for f in children(group, "FEATURE") {
                let name = leaf(f, "FNAME")
                    .ok()
                    .flatten()
                    .filter(|s| s.len() <= 60 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b)))
                    .unwrap_or("unclassified");
                let unit = one(f, "FUNIT").ok().and_then(|node| match node {
                    None => Some(None),
                    Some(_) => leaf(f, "FUNIT").ok().flatten().map(Some),
                });
                let scalar = leaf(f, "FVALUE").ok().flatten().zip(unit).filter(|_| {
                    !dynamic
                        && !qualified_identity
                        && group.attributes().len() == 0
                        && f.attributes().len() == 0
                        && f.children().filter(Node::is_element).all(|n| {
                            n.tag_name().namespace() == f.tag_name().namespace()
                                && matches!(n.tag_name().name(), "FNAME" | "FVALUE" | "FUNIT")
                                && n.attributes().len() == 0
                        })
                });
                technical.feature(release, class, name, xml_value(f), scalar)?;
            }
        } else {
            classifications.push(xml_value(group));
        }
    }
    if !classifications.is_empty() {
        raw(&mut c, "catalogue/bmecat/classifications".into(), &json!(classifications))?;
    }
    technical.finish(&mut c)?;
    Ok(c)
}

fn children<'a>(parent: Element<'a>, name: &'a str) -> impl Iterator<Item = Element<'a>> {
    parent.children().filter(move |n| {
        n.is_element() && n.tag_name().name() == name && n.tag_name().namespace() == parent.tag_name().namespace()
    })
}

fn one<'a>(parent: Element<'a>, name: &'a str) -> Result<Option<Element<'a>>, String> {
    let mut matches = children(parent, name);
    let node = matches.next();
    if matches.next().is_some() {
        return Err(format!("ambiguous duplicate {name}"));
    }
    Ok(node)
}

fn leaf<'a>(parent: Element<'a>, name: &'a str) -> Result<Option<&'a str>, String> {
    let Some(node) = one(parent, name)? else { return Ok(None) };
    if node.children().any(|n| n.is_element() || n.is_pi()) {
        return Err(format!("{name} must be a text field"));
    }
    // Text may be split by a comment. Do not silently use the first fragment.
    let mut parts = node.children().filter_map(|n| n.is_text().then(|| n.text()).flatten());
    let text = parts.next();
    if parts.next().is_some() {
        return Err(format!("{name} contains fragmented text"));
    }
    Ok(text)
}

fn xml_value(node: Element<'_>) -> Value {
    // Preserve names/attributes, repeated values and text order. Whitespace between child
    // elements is formatting only. Namespace-qualified names stay qualified when different.
    let attributes: BTreeMap<_, _> = node
        .attributes()
        .map(|a| (a.namespace().map_or_else(|| a.name().into(), |ns| format!("{{{ns}}}{}", a.name())), a.value()))
        .collect();
    let mixed = node.children().any(|n| n.is_element());
    let content: Vec<_> = node
        .children()
        .filter_map(|n| {
            if n.is_element() {
                let tag = n.tag_name();
                let name = if tag.namespace() == node.tag_name().namespace() {
                    tag.name().into()
                } else {
                    format!("{{{}}}{}", tag.namespace().unwrap_or_default(), tag.name())
                };
                Some(Value::Array(vec![Value::String(name), xml_value(n)]))
            } else if n.is_text() {
                n.text().filter(|s| !mixed || !s.trim().is_empty()).map(|s| json!(s))
            } else {
                None
            }
        })
        .collect();
    match (attributes.is_empty(), content.as_slice()) {
        (true, [text]) if text.is_string() => text.clone(),
        (true, []) => json!(""),
        (true, _) => Value::Array(content),
        _ => Value::Object(Map::from_iter([
            ("attributes".into(), json!(attributes)),
            ("content".into(), Value::Array(content)),
        ])),
    }
}

fn packed(parent: Element<'_>, name: &str) -> Option<Value> {
    let values: Vec<_> = children(parent, name).map(xml_value).collect();
    (!values.is_empty()).then_some(Value::Array(values))
}

fn insert_xml(target: &mut Map<String, Value>, parent: Element<'_>, name: &str) {
    if let Some(xml) = packed(parent, name) {
        target.insert(name.into(), xml);
    }
}

fn store_groups(c: &mut Candidate, node: Element<'_>, section: &str, except: &[&str]) -> Result<(), String> {
    let mut groups = BTreeMap::<String, Vec<Value>>::new();
    for n in node.children().filter(Node::is_element) {
        let tag = n.tag_name();
        let name = if tag.namespace() == node.tag_name().namespace() {
            if except.contains(&tag.name()) {
                continue;
            }
            tag.name().into()
        } else {
            format!("{{{}}}{}", tag.namespace().unwrap_or_default(), tag.name())
        };
        groups.entry(name).or_default().push(xml_value(n));
    }
    for (name, group) in groups {
        raw(c, format!("catalogue/bmecat/{section}/{name}"), &Value::Array(group))?;
    }
    Ok(())
}
