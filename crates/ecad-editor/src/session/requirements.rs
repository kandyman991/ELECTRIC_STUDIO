use super::Session;
use ecad_model::requirements::ParameterRef;
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RequirementRow {
    pub id: String,
    pub label: String,
    pub section: String,
    pub location: String,
    pub record: String,
    pub parameters: Vec<(String, String, bool)>,
    pub devices: Vec<String>,
    pub issues: Vec<String>,
}

impl Session {
    pub(super) fn requirement_rows(&self) -> Vec<RequirementRow> {
        let project = self.editor.project();
        if project.requirements.items.is_empty() {
            return Vec::new();
        }
        let mut devices = std::collections::BTreeMap::<_, Vec<_>>::new();
        let mut findings = std::collections::BTreeMap::<_, Vec<_>>::new();
        for check in self.editor.checks() {
            if let ecad_rules::Target::Requirement(id) = check.target {
                findings.entry(id).or_default().push(check.message);
            }
        }
        for (&device, &requirement) in &project.requirements.device_links {
            devices.entry(requirement).or_default().push(project.device_selector(device));
        }
        let mut rows: Vec<_> = project
            .requirements
            .items
            .values()
            .map(|requirement| {
                let mut record = requirement.clone();
                for parameter in record.parameters.values_mut() {
                    parameter.provenance = None;
                    parameter.verification = None;
                }
                let parameters = requirement
                    .parameters
                    .keys()
                    .map(|key| {
                        let reference = ParameterRef { requirement: requirement.id, parameter: key.clone() };
                        let value = project.requirements.resolve(&reference).ok().and_then(|resolved| resolved.value);
                        let label = match value {
                            Some(ecad_model::requirements::ParameterValue::Quantity { value, unit }) => {
                                format!("{value} {unit}")
                            }
                            Some(ecad_model::requirements::ParameterValue::Count { value }) => value.to_string(),
                            Some(ecad_model::requirements::ParameterValue::Boolean { value }) => value.to_string(),
                            Some(ecad_model::requirements::ParameterValue::Text { text }) => text,
                            None => "Unresolved".into(),
                        };
                        (key.clone(), label, project.requirements.verification_matches(&reference).unwrap_or(false))
                    })
                    .collect();
                RequirementRow {
                    id: requirement.id.0.to_string(),
                    label: if requirement.description.is_empty() {
                        format!("{:?}", requirement.kind)
                    } else {
                        requirement.description.clone()
                    },
                    section: project.section_designation(requirement.section),
                    location: requirement.location.map(|id| project.location_designation(id)).unwrap_or_default(),
                    record: serde_json::to_string_pretty(&record).unwrap_or_default(),
                    parameters,
                    devices: devices.remove(&requirement.id).unwrap_or_default(),
                    issues: findings.remove(&requirement.id).unwrap_or_default(),
                }
            })
            .collect();
        rows.sort_by(|a, b| {
            (&a.section, &a.location, &a.label, &a.id).cmp(&(&b.section, &b.location, &b.label, &b.id))
        });
        rows
    }
}
