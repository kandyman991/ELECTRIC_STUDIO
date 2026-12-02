//! Class/feature/unit evidence comes from ETIM International's 8.0 and 10.0 English metric IXF.
//! See docs/MANUFACTURER_IMPORT.md for the supported tuples and licensing.

use super::{Candidate, MAX_PROPERTIES, raw};
use ecad_model::product::{Spec, SpecValue};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) struct Technical {
    format: &'static str,
    raw: BTreeMap<String, Vec<Value>>,
    mapped: BTreeMap<&'static str, Vec<Option<Value>>>,
}

impl Technical {
    pub fn new(format: &'static str) -> Self {
        Self { format, raw: BTreeMap::new(), mapped: BTreeMap::new() }
    }

    pub fn feature(
        &mut self,
        release: &str,
        class: &str,
        feature: &str,
        source: Value,
        scalar: Option<(&str, Option<&str>)>,
    ) -> Result<(), String> {
        let safe = |s: &str| s.len() <= 60 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b));
        if ![release, class, feature].into_iter().all(safe) {
            return Err("invalid classification or feature identifier".into());
        }
        let name = format!("catalogue/feature/{}/{release}/{class}/{feature}", self.format);
        self.raw.entry(name).or_default().push(source);
        if let Some(mapping) = mapping(release, class, feature) {
            self.mapped
                .entry(mapping.key())
                .or_default()
                .push(scalar.and_then(|(value, unit)| mapping.convert(value, unit)));
        }
        if self.raw.len() > MAX_PROPERTIES {
            return Err("too many catalogue properties on one product".into());
        }
        Ok(())
    }

    pub fn finish(self, c: &mut Candidate) -> Result<(), String> {
        for (name, values) in self.raw {
            raw(c, name, &Value::Array(values))?;
        }
        for (key, mut proposals) in self.mapped {
            if proposals.len() == 1
                && let Some(Some(value)) = proposals.pop()
            {
                c.fields.insert(key.into(), value);
            }
        }
        Ok(())
    }
}

enum Mapping {
    Quantity { key: &'static str, unit_code: &'static str, unit: &'static str },
    Dimension(&'static str),
    Power,
    Frequency,
    Protection { excluded: &'static [&'static str] },
    Mounting,
    Contact,
}

use Mapping::*;

impl Mapping {
    fn key(&self) -> &'static str {
        match self {
            Quantity { key, .. } | Dimension(key) => key,
            Power => "spec/power",
            Frequency => "spec/frequency",
            Protection { .. } => "spec/ip_rating",
            Mounting => "mounting",
            Contact => "spec/contact",
        }
    }

    fn convert(&self, value: &str, unit_id: Option<&str>) -> Option<Value> {
        let unit_matches = |expected: &str, symbol: &str| {
            unit_id.is_none_or(|u| !expected.is_empty() && (u == expected || u == symbol))
        };
        let number = || {
            // ETIM decimal values use the dot, without thousands separators, exponents, signs
            // other than minus, qualifiers or unit suffixes.
            if !value.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-')) {
                return None;
            }
            value.parse::<f64>().ok().filter(|n| n.is_finite())
        };
        let quantity = |value, unit: &str| SpecValue::Quantity { value, unit: unit.into() };
        let text = |text: &str| SpecValue::Text { text: text.into() };
        let typed = match self {
            Quantity { unit_code, unit, .. } if unit_matches(unit_code, unit) => {
                let n = number()?;
                if (*unit == "1" && (n < 0.0 || n.fract() != 0.0 || (self.key() == "spec/poles" && n == 0.0)))
                    || (*unit != "1" && n <= 0.0)
                {
                    return None;
                }
                quantity(n, unit)
            }
            Dimension(_) if unit_matches("EU570448", "mm") => return number().filter(|n| *n > 0.0).map(|n| json!(n)),
            Power if unit_matches("EU570054", "W") => quantity(number().filter(|n| *n > 0.0)? / 1000.0, "kW"),
            Frequency if unit_id.is_none() => match value {
                "EV008013" => quantity(50.0, "Hz"),
                "EV008017" => quantity(60.0, "Hz"),
                _ => return None,
            },
            Protection { excluded } if unit_id.is_none() && !excluded.contains(&value) => text(match value {
                "EV006405" => "IP20",
                "EV006409" => "IP2X",
                "EV006418" => "IP44",
                "EV006419" => "IP54",
                "EV006420" => "IP55",
                "EV006421" => "IP65",
                "EV006422" => "IP66",
                "EV006423" => "IP67",
                _ => return None,
            }),
            Mounting if unit_id.is_none() && value == "EV000242" => {
                return Some(json!(ecad_model::product::Mounting::Other("DIN rail".into())));
            }
            Contact if unit_id.is_none() => text(match value {
                "EV000490" => "NC",
                "EV000462" => "NO",
                _ => return None,
            }),
            _ => return None,
        };
        let name = self.key().strip_prefix("spec/")?;
        Some(json!(Spec { name: name.into(), raw: value.into(), unknown: false, value: Some(typed) }))
    }
}

/// xChange can name a class revision as well as a release. If it does, the two must
/// agree with the IXF evidence before the record can assert a typed value.
pub(super) fn class_version_matches(release: &str, class: &str, version: u64) -> bool {
    let expected = match (release, class) {
        ("8.0", "EC000320") => 7,
        ("8.0", "EC001437") => 6,
        ("10.0", "EC000003" | "EC000074" | "EC000189" | "EC000905") => 10,
        ("10.0", "EC000030" | "EC000042" | "EC000058" | "EC000066" | "EC001855" | "EC002544") => 9,
        ("10.0", "EC000320" | "EC001258" | "EC002591" | "EC002593") => 8,
        ("10.0", "EC000737" | "EC001437" | "EC002033" | "EC002622") => 7,
        ("10.0", "EC000599") => 5,
        _ => return false,
    };
    version == expected
}

fn mapping(release: &str, class: &str, feature: &str) -> Option<Mapping> {
    if release != "10.0" && !(release == "8.0" && matches!(class, "EC000320" | "EC001437")) {
        return None;
    }
    let quantity = |key, unit_code, unit| Quantity { key, unit_code, unit };
    let breaker = matches!(class, "EC000003" | "EC000042" | "EC000905");
    match feature {
        "EF000228" if breaker || class == "EC001855" => Some(quantity("spec/rated_voltage", "EU570079", "V")),
        "EF000227" if breaker => Some(quantity("spec/rated_current", "EU570459", "A")),
        "EF008250" if class == "EC001855" => Some(quantity("spec/rated_current", "EU570459", "A")),
        "EF008618" if matches!(class, "EC000042" | "EC000905") => Some(quantity("spec/poles", "", "1")),
        "EF001391" if matches!(class, "EC000003" | "EC000074") => Some(quantity("spec/poles", "", "1")),
        "EF007051" if matches!(class, "EC000320" | "EC000737") => Some(Power),
        "EF005455" if matches!(class, "EC000003" | "EC000905") => Some(Frequency),
        "EF005474" if class == "EC000058" => Some(Protection { excluded: &["EV006409"] }),
        "EF005474" if class == "EC001855" => Some(Protection { excluded: &["EV006405", "EV006409", "EV006418"] }),
        "EF005474"
            if breaker
                || matches!(
                    class,
                    "EC000030"
                        | "EC000074"
                        | "EC000320"
                        | "EC001258"
                        | "EC001437"
                        | "EC002033"
                        | "EC002544"
                        | "EC002591"
                        | "EC002593"
                ) =>
        {
            Some(Protection { excluded: &[] })
        }
        "EF000003" if matches!(class, "EC000003" | "EC000905") => Some(Mounting),
        "EF000029" if class == "EC000189" => Some(Contact),
        "EF008255" if matches!(class, "EC000030" | "EC001258" | "EC001437" | "EC002033" | "EC002591" | "EC002593") => {
            Some(quantity("spec/nc_contacts", "", "1"))
        }
        "EF008808" if class == "EC000003" => Some(Dimension("width")),
        "EF008809" if class == "EC000003" => Some(Dimension("height")),
        "EF008810" if class == "EC000003" => Some(Dimension("depth")),
        "EF000008" | "EF000040" | "EF000049"
            if matches!(
                class,
                "EC000058"
                    | "EC000066"
                    | "EC000074"
                    | "EC000189"
                    | "EC000320"
                    | "EC000599"
                    | "EC001258"
                    | "EC001437"
                    | "EC002622"
            ) =>
        {
            Some(Dimension(match feature {
                "EF000008" => "width",
                "EF000040" => "height",
                _ => "depth",
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_values_use_the_published_feature_meanings_and_units() {
        let cases = [
            ("EC000320", "EF007051", "150", Some("W"), "spec/power", json!(0.15)),
            ("EC000003", "EF008810", "52.5", Some("EU570448"), "depth", json!(52.5)),
            ("EC000905", "EF000003", "EV000242", None, "mounting", json!({"other":"DIN rail"})),
            ("EC000905", "EF005455", "EV008013", None, "spec/frequency", json!(50.0)),
            ("EC000189", "EF000029", "EV000462", None, "spec/contact", json!("NO")),
        ];
        for (class, feature, value, unit, field, expected) in cases {
            let rule = mapping("10.0", class, feature).unwrap();
            assert_eq!(rule.key(), field);
            let result = rule.convert(value, unit).unwrap();
            if field.starts_with("spec/") {
                assert_eq!(result["value"].get("value").or_else(|| result["value"].get("text")), Some(&expected));
            } else {
                assert_eq!(result, expected);
            }
        }
        assert!(mapping("8.0", "EC001437", "EF008255").is_some());
        assert!(mapping("8.0", "EC000042", "EF000227").is_none());
        assert!(mapping("10.0", "EC000066", "EF001364").is_none()); // Rated power at AC-3, 400 V
        assert!(mapping("10.0", "EC000042", "EF000218").is_none()); // Built-in depth
        assert!(mapping("10.0", "EC000003", "EF005455").unwrap().convert("EV008015", None).is_none());
    }
}
