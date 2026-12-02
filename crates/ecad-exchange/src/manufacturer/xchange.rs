use super::{
    MAX_DEPTH, MAX_FIELD, MAX_RECORDS, begin, candidate,
    etim::{Technical, class_version_matches},
    identifier, push, raw,
};
use ecad_model::catalogue::{Candidate, Parsed, Rejected};
use serde::de::{DeserializeSeed, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn parse(bytes: &[u8]) -> Result<Parsed, String> {
    let mut decoder = serde_json::Deserializer::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes));
    let mut nodes = 5_000_000;
    let catalog = Json { depth: 0, nodes: &mut nodes }
        .deserialize(&mut decoder)
        .and_then(|v| decoder.end().map(|()| v))
        .map_err(|e| format!("invalid ETIM xChange JSON: {e}"))?;
    let root = object(&catalog, "catalogue")?;
    let version = root.get("SchemaVersion").and_then(Value::as_str).unwrap_or("(missing or non-text)");
    if version != "2.0" {
        return Err(format!("unsupported ETIM xChange SchemaVersion {version:?}; request an xChange 2.0 FULL export"));
    }
    if required_text(root, "CatalogueType")? != "FULL" {
        return Err("unsupported ETIM xChange CatalogueType; request a FULL export".into());
    }
    let id = required_text(root, "CatalogueId")?;
    let valid_from = required_text(root, "CatalogueValidityStart")?;
    let languages = required_array(root, "Language")?;
    if languages.is_empty() || languages.iter().any(|v| !v.as_str().is_some_and(identifier)) {
        return Err("xChange requires a nonempty Language array of language codes".into());
    }
    let suppliers = required_array(root, "Supplier")?;
    let mut parsed = begin(vec![format!(
        "ETIM xChange 2.0 FULL, catalogue {id:?}, edition {:?}, valid from {valid_from:?}",
        root.get("CatalogueVersion").and_then(Value::as_str).unwrap_or("")
    )]);
    let mut supplier_ids = BTreeSet::new();
    let mut ambiguous = BTreeSet::new();
    for supplier in suppliers {
        let supplier = object(supplier, "Supplier")?;
        let name = required_text(supplier, "SupplierName")?;
        let gln = optional_text(supplier, "SupplierIdGln")?;
        let duns = optional_text(supplier, "SupplierIdDuns")?;
        let supplier_id = gln.or(duns).unwrap_or(name);
        if !supplier_ids.insert(supplier_id) {
            return Err("duplicate xChange supplier identity".into());
        }
        let properties: Map<_, _> =
            supplier.iter().filter(|(k, _)| k.as_str() != "Product").map(|(k, v)| (k.clone(), v.clone())).collect();
        let properties = Value::Object(properties);
        let mut item_rows = BTreeMap::<&str, Vec<usize>>::new();
        let products = required_array(supplier, "Product")?;
        if products.is_empty() {
            return Err("xChange Supplier/Product is empty".into());
        }
        for value in products {
            let row = parsed.rows_read + 1;
            if let Some(items) = value.get("TradeItem").and_then(Value::as_array) {
                for item in items {
                    if let Some(id) = item.pointer("/ItemIdentification/SupplierItemNumber").and_then(Value::as_str) {
                        item_rows.entry(id).or_default().push(row);
                    }
                }
            }
            push(&mut parsed, |row| product(value, row, &properties, languages))?;
        }
        ambiguous.extend(item_rows.into_values().filter(|rows| rows.len() > 1).flatten());
    }
    parsed.candidates.retain(|c| {
        if ambiguous.contains(&c.row) {
            parsed.rejected.push(Rejected { row: c.row, why: "duplicate supplier trade item number".into() });
            false
        } else {
            true
        }
    });
    Ok(parsed)
}

fn product(value: &Value, row: usize, supplier: &Value, languages: &[Value]) -> Result<Candidate, String> {
    let p = object(value, "Product")?;
    let id = p.get("ProductIdentification").ok_or("missing ProductIdentification")?;
    let id = object(id, "ProductIdentification")?;
    let maker = required_text(id, "ManufacturerName")?;
    let number = required_text(id, "ManufacturerProductNumber")?;
    let descriptions = match p.get("ProductDetails") {
        Some(details) => required_array(object(details, "ProductDetails")?, "ProductDescriptions")?.as_slice(),
        None => &[],
    };
    let default = languages.first().and_then(Value::as_str);
    let primary = descriptions
        .iter()
        .find(|d| d.get("DescriptionLanguage").and_then(Value::as_str).is_none_or(|lang| Some(lang) == default))
        .or_else(|| descriptions.first());
    let mut description = None;
    for d in descriptions {
        let d_map = object(d, "ProductDescriptions")?;
        let minimal = required_text(d_map, "MinimalProductDescription")?;
        if primary.is_some_and(|p| std::ptr::eq(p, d)) {
            description = optional_text(d_map, "UniqueMainProductDescription")?.or(Some(minimal));
        }
    }
    let mut c = candidate(row, maker, number, description)?;
    raw(&mut c, "catalogue/xchange/supplier".into(), supplier)?;
    raw(&mut c, "catalogue/xchange/languages".into(), &json!(languages))?;
    for (name, data) in p {
        match name.as_str() {
            "EtimClassification" => continue,
            "TradeItem" => check_trade_items(data)?,
            _ => {}
        }
        raw(&mut c, format!("catalogue/xchange/{name}"), data)?;
    }
    let mut technical = Technical::new("xchange");
    let mut classifications = Vec::new();
    if let Some(groups) = p.get("EtimClassification") {
        for group in array(groups, "EtimClassification")? {
            let group = object(group, "EtimClassification item")?;
            let release = required_text(group, "EtimReleaseVersion")?;
            let class = required_text(group, "EtimClassCode")?;
            classifications.push(Value::Object(
                group.iter().filter(|(k, _)| *k != "EtimFeatures").map(|(k, v)| (k.clone(), v.clone())).collect(),
            ));
            let class_matches = !group.contains_key("EtimDynamicReleaseDate")
                && group
                    .get("EtimClassVersion")
                    .is_none_or(|v| v.as_u64().is_some_and(|version| class_version_matches(release, class, version)));
            if let Some(features) = group.get("EtimFeatures") {
                for f in array(features, "EtimFeatures")? {
                    let feature = object(f, "EtimFeatures item")?;
                    let code = required_text(feature, "EtimFeatureCode")?;
                    // xChange 2.0 derives the unit from the release, class and feature. Only a
                    // lone numeric value or code is eligible; details and ranges are retained.
                    let scalar =
                        if feature.len() == 2 && class_matches {
                            optional_text(feature, "EtimValueNumeric")?
                                .filter(|s| !s.starts_with("EV"))
                                .or(optional_text(feature, "EtimValueCode")?.filter(|s| s.starts_with("EV")))
                        } else {
                            None
                        };
                    technical.feature(release, class, code, f.clone(), scalar.map(|s| (s, None)))?;
                }
            }
        }
        raw(&mut c, "catalogue/xchange/classifications".into(), &Value::Array(classifications))?;
    }
    technical.finish(&mut c)?;
    Ok(c)
}

fn check_trade_items(items: &Value) -> Result<(), String> {
    for item in array(items, "TradeItem")? {
        let item = object(item, "TradeItem entry")?;
        let id = item.get("ItemIdentification").ok_or("missing TradeItem/ItemIdentification")?;
        required_text(object(id, "ItemIdentification")?, "SupplierItemNumber")?;
    }
    Ok(())
}

fn object<'a>(v: &'a Value, name: &str) -> Result<&'a Map<String, Value>, String> {
    v.as_object().ok_or_else(|| format!("{name} must be a JSON object"))
}

fn array<'a>(v: &'a Value, name: &str) -> Result<&'a Vec<Value>, String> {
    v.as_array().ok_or_else(|| format!("{name} must be a JSON array"))
}

fn required_array<'a>(m: &'a Map<String, Value>, name: &str) -> Result<&'a Vec<Value>, String> {
    array(m.get(name).ok_or_else(|| format!("missing {name}"))?, name)
}

fn required_text<'a>(m: &'a Map<String, Value>, name: &str) -> Result<&'a str, String> {
    optional_text(m, name)?.filter(|s| !s.trim().is_empty()).ok_or_else(|| format!("missing or empty {name}"))
}

fn optional_text<'a>(m: &'a Map<String, Value>, name: &str) -> Result<Option<&'a str>, String> {
    m.get(name).map(|v| v.as_str().ok_or_else(|| format!("{name} must be a JSON string"))).transpose()
}

// serde_json::Value alone accepts duplicate object keys (the last wins). Keep its numeric and
// string handling, but reject ambiguous keys at every level and bound the whole decoded tree.
struct Json<'a> {
    depth: usize,
    nodes: &'a mut usize,
}

impl<'de> DeserializeSeed<'de> for Json<'_> {
    type Value = Value;

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        if self.depth > MAX_DEPTH || *self.nodes == 0 {
            return Err(D::Error::custom("xChange exceeds the depth or node limit"));
        }
        *self.nodes -= 1;
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Json<'_> {
    type Value = Value;

    fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("a bounded JSON value")
    }

    fn visit_bool<E: Error>(self, v: bool) -> Result<Value, E> {
        Ok(json!(v))
    }

    fn visit_i64<E: Error>(self, v: i64) -> Result<Value, E> {
        Ok(json!(v))
    }

    fn visit_u64<E: Error>(self, v: u64) -> Result<Value, E> {
        Ok(json!(v))
    }

    fn visit_f64<E: Error>(self, v: f64) -> Result<Value, E> {
        serde_json::Number::from_f64(v).map(Value::Number).ok_or_else(|| E::custom("nonfinite JSON value"))
    }

    fn visit_unit<E: Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_str<E: Error>(self, v: &str) -> Result<Value, E> {
        if v.len() > MAX_FIELD {
            return Err(E::custom("xChange exceeds the field length limit"));
        }
        Ok(Value::String(v.into()))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(v) = seq.next_element_seed(Json { depth: self.depth + 1, nodes: self.nodes })? {
            if values.len() == MAX_RECORDS {
                return Err(A::Error::custom("xChange exceeds the array entry limit"));
            }
            values.push(v);
        }
        Ok(Value::Array(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut fields = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if key.len() > 256 || key.chars().any(char::is_control) || fields.len() == super::MAX_PROPERTIES {
                return Err(A::Error::custom("xChange exceeds the object field limit"));
            }
            if fields.contains_key(&key) {
                return Err(A::Error::custom("duplicate xChange object key"));
            }
            fields.insert(key, map.next_value_seed(Json { depth: self.depth + 1, nodes: self.nodes })?);
        }
        Ok(Value::Object(fields))
    }
}
