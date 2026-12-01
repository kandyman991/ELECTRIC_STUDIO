//! Built-in IEC examples. A changed circuit has a new file and revision.

use super::{Result, Template, invalid};

macro_rules! builtins {
    ($( $name:literal ),* $(,)?) => {
        pub const NAMES: &[&str] = &[$($name),*];

        pub(super) fn definition(name: &str, revision: u32) -> Option<&'static str> {
            match (name, revision) {
                $(($name, 1) => Some(include_str!(concat!("builtins/", $name, "@1.json"))),)*
                _ => None,
            }
        }

        pub fn get(name: &str, revision: u32) -> Result<Template> {
            let bytes = definition(name, revision)
                .ok_or_else(|| invalid(format!("unknown built-in template {name}@{revision}")))?;
            let template: Template = serde_json::from_str(bytes).map_err(|error| invalid(error.to_string()))?;
            template.validate()?;
            Ok(template)
        }
    };
}

builtins![
    "iec.supply",
    "iec.dol",
    "iec.reversing",
    "iec.supply_24v",
    "iec.plc_di",
    "iec.plc_do",
    "iec.sensor",
    "iec.pushbutton",
    "iec.lamp",
    "iec.safety_relay",
];
