//! Project-owned terminal identities projected into a machine overview.
use crate::{
    CableCore, ConnectionId, DeviceId, Endpoint, LayoutKind, PageId, PanelItemId, PanelItemKind, Project, TerminalId,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub struct MachineConductor {
    pub id: ConnectionId,
    pub from: Endpoint,
    pub to: Endpoint,
    pub number: Option<String>,
    pub core: Option<CableCore>,
    pub cross_section: String,
}

impl Project {
    /// A device's own block takes precedence; otherwise, the nearest placed ancestor.
    fn machine_device_blocks(&self, page: PageId) -> BTreeMap<DeviceId, PanelItemId> {
        let mut blocks = BTreeMap::new();
        if self.panels.get(&page).map(|p| p.kind) != Some(LayoutKind::Machine) {
            return blocks;
        }
        let mut locations = BTreeMap::new();
        for item in self.panel_items_on(page) {
            match item.kind {
                PanelItemKind::Device { device } => {
                    blocks.insert(device, item.id);
                }
                PanelItemKind::Location { location } => {
                    locations.insert(location, item.id);
                }
                _ => {}
            }
        }
        for d in self.devices.values() {
            if blocks.contains_key(&d.id) {
                continue;
            }
            let mut at = d.location;
            for _ in 0..=16 {
                let Some(id) = at else { break };
                if let Some(item) = locations.get(&id) {
                    blocks.insert(d.id, *item);
                    break;
                }
                at = self.structure.locations.get(&id).and_then(|l| l.parent);
            }
        }
        blocks
    }

    pub fn machine_terminals_by_block(&self, page: PageId) -> BTreeMap<PanelItemId, Vec<TerminalId>> {
        let owners = self.machine_device_blocks(page);
        let mut by_block = BTreeMap::<_, Vec<_>>::new();
        for t in self.terminals.values() {
            if let Some(block) = owners.get(&t.device) {
                by_block.entry(*block).or_default().push(t.id);
            }
        }
        by_block
    }

    pub fn machine_block_devices(&self, page: PageId, item: PanelItemId) -> BTreeSet<DeviceId> {
        self.machine_device_blocks(page)
            .into_iter()
            .filter_map(|(device, block)| (block == item).then_some(device))
            .collect()
    }

    pub fn machine_conductors(&self) -> impl Iterator<Item = MachineConductor> + '_ {
        let endpoint = |r: &crate::ConnectionRef| {
            let f = self.functions.get(&r.function)?;
            f.node.map(Endpoint::Node).or_else(|| f.terminals.get(&r.point).copied().map(Endpoint::Terminal))
        };
        let drawn = self.connections.values().filter_map(move |w| {
            Some(MachineConductor {
                id: w.id,
                from: endpoint(&w.from)?,
                to: endpoint(&w.to)?,
                number: w.wire_number.clone(),
                core: w.spec.cable.clone(),
                cross_section: w.spec.cross_section.clone(),
            })
        });
        drawn.chain(self.undrawn.values().map(|w| MachineConductor {
            id: w.id,
            from: w.from,
            to: w.to,
            number: w.wire_number.clone(),
            core: w.spec.cable.clone(),
            cross_section: w.spec.cross_section.clone(),
        }))
    }
}
