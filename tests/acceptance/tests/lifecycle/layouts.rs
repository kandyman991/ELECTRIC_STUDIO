//! M15 acceptance: cabinet, door and machine layouts on the M13/M14 generated conveyor and its
//! retrofit (ROADMAP M15, cumulative scenario steps 1–16). Synthetic, repository-owned product
//! geometry only: every size, clearance and cut-out below is this fixture's own data.

use super::*;
use ecad_model::layouts::LayoutFinding;
use ecad_model::panel::{LayoutKind, PanelItemKind};
use ecad_model::{DeviceId, PageId, PanelItemId, Point};
use std::collections::BTreeMap;

fn page_named(p: &Project, name: &str) -> PageId {
    p.pages.values().find(|pg| pg.name == name).unwrap_or_else(|| panic!("page {name}")).id
}

fn product_of(p: &Project, tag: &str) -> String {
    let d = p.device_by_tag(tag).unwrap_or_else(|| panic!("{tag}"));
    p.parts[&d.parts[0].product].number.clone()
}

fn findings(p: &Project, page: PageId) -> Vec<LayoutFinding> {
    p.layout_findings().into_iter().filter(|f| f.page == page).collect()
}

fn rules(f: &[LayoutFinding]) -> BTreeSet<&'static str> {
    f.iter().map(|f| f.rule).collect()
}

/// Every device's layout position, by device.
fn positions(p: &Project) -> BTreeMap<DeviceId, (PageId, Point, u16)> {
    p.panel_items
        .values()
        .filter_map(|i| match i.kind {
            PanelItemKind::Device { device } => Some((device, (i.page, i.at, i.rotation()))),
            _ => None,
        })
        .collect()
}

fn engineering_files(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    files(root).into_iter().filter(|(p, _)| !p.starts_with(".ecad")).collect()
}

fn len(points: &[(f64, f64)]) -> f64 {
    points.windows(2).map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt()).sum()
}

fn pts(points: &[(f64, f64)]) -> String {
    points.iter().map(|(x, y)| format!("{x},{y}")).collect::<Vec<_>>().join(" ")
}

#[test]
fn layouts_place_route_and_survive_the_retrofit_without_moving_anything() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    // 1. The original conveyor, built through the machine-centric workflow (M11–M13).
    prepared_retrofit_original(root);
    let original = ecad_project::load(root).unwrap();
    let l1 = page_named(&original, "L1");

    // 2–3. The cabinet: plate L1 shows +CAB.P; the original equipment stays where the fixture
    // placed it from its products' sizes; the enclosure and end stops are mechanical products
    // counted under their locations; the rails are made compact (the cabinet as built has no
    // spare rail), with an end stop after the last device of each row.
    let rails: Vec<(PanelItemId, f64)> = original
        .panel_items_on(l1)
        .into_iter()
        .filter(|i| i.kind == PanelItemKind::Rail)
        .map(|i| (i.id, i.at.y + ecad_model::panel::RAIL_WIDTH / 2.0))
        .collect();
    assert_eq!(rails.len(), 2);
    let mut ops: Vec<(&str, Value)> = vec![
        ("set_layout", json!({"page":"L1","location":"+CAB.P"})),
        (
            "create_product",
            json!({"kind":"commercial","number":"EX-ENC-6080","manufacturer":"Example","description":"Enclosure 600 x 800 x 250","class":"enclosure","mechanical":"yes"}),
        ),
        ("edit_product", json!({"product":"EX-ENC-6080","field":"width","value":"600"})),
        ("edit_product", json!({"product":"EX-ENC-6080","field":"height","value":"800"})),
        ("edit_product", json!({"product":"EX-ENC-6080","field":"depth","value":"250"})),
        ("add_location_product", json!({"location":"+CAB","product":"EX-ENC-6080"})),
        (
            "create_product",
            json!({"kind":"commercial","number":"EX-ENDSTOP","manufacturer":"Example","description":"DIN rail end stop","class":"end stop","mechanical":"yes"}),
        ),
        ("edit_product", json!({"product":"EX-ENDSTOP","field":"width","value":"9"})),
        ("edit_product", json!({"product":"EX-ENDSTOP","field":"height","value":"50"})),
        ("edit_product", json!({"product":"EX-ENDSTOP","field":"mounting","value":"din rail"})),
        ("add_location_product", json!({"location":"+CAB.P","product":"EX-ENDSTOP","quantity":2})),
    ];
    let mut ends = Vec::new();
    for (rail, centre) in &rails {
        let row_end = original
            .panel_items_on(l1)
            .into_iter()
            .filter(|i| {
                matches!(i.kind, PanelItemKind::Device { .. }) && original.mounting_rail(i).map(|r| r.id) == Some(*rail)
            })
            .map(|i| original.layout_rect(i).max.x)
            .fold(0.0, f64::max);
        let start = original.panel_items[rail].at.x;
        let length = row_end + 5.0 + 9.0 + 6.0 - start;
        ends.push(start + length);
        ops.push(("place_on_layout", json!({"page":"L1","product":"EX-ENDSTOP","x":row_end + 5.0,"y":centre - 25.0})));
        // The rail is shortened by replacing it with a compact one of the same product.
        ops.push(("remove_layout_item", json!({"item":rail.0.to_string()})));
        ops.push(("add_rail", json!({"page":"L1","x":start,"y":centre - 17.5,"length":length})));
    }
    edit(root, &ops).unwrap();

    // 4. The door: +CAB.D, the operator devices' front views and cut-outs from their products.
    let door_tags = ["-S0", "-S1", "-S2", "-S3", "-H1", "-H2"];
    let mut ops: Vec<(&str, Value)> = vec![(
        "add_layout_page",
        json!({"kind":"door","width":600,"height":800,"location":"+CAB.D","margin":30,"name":"L2","after":"L1"}),
    )];
    let p = ecad_project::load(root).unwrap();
    let mut seen = BTreeSet::new();
    for tag in door_tags {
        let number = product_of(&p, tag);
        if !seen.insert(number.clone()) {
            continue;
        }
        let (size, cutout) = if tag == "-S0" { ("60", "round 22.5 holes 0,-24,3.2") } else { ("30", "round 22.5") };
        for (field, value) in
            [("width", size), ("height", size), ("depth", "45"), ("mounting", "door"), ("cutout", cutout)]
        {
            ops.push(("edit_product", json!({"product":number,"field":field,"value":value})));
        }
    }
    let door_at = [(400.0, 520.0), (100.0, 500.0), (160.0, 500.0), (220.0, 500.0), (100.0, 600.0), (160.0, 600.0)];
    for (tag, (x, y)) in door_tags.iter().zip(door_at) {
        ops.push(("place_on_layout", json!({"page":"L2","device":tag,"x":x,"y":y})));
    }
    // 5. The machine: +CONV over 8 x 3 m, the cabinet as a location, the motor and sensors.
    ops.push((
        "add_layout_page",
        json!({"kind":"machine","width":8000,"height":3000,"location":"+CONV","name":"M1","after":"L2"}),
    ));
    for (tag, size) in [("-M1", ("250", "200")), ("-B1", ("60", "30")), ("-B2", ("60", "30"))] {
        let number = product_of(&p, tag);
        if seen.insert(number.clone()) {
            ops.push(("edit_product", json!({"product":number,"field":"width","value":size.0})));
            ops.push(("edit_product", json!({"product":number,"field":"height","value":size.1})));
        }
    }
    ops.push(("place_on_layout", json!({"page":"M1","location":"+CAB","x":200,"y":1000})));
    ops.push(("place_on_layout", json!({"page":"M1","device":"-M1","x":6500,"y":1200})));
    ops.push(("place_on_layout", json!({"page":"M1","device":"-B1","x":1500,"y":400})));
    ops.push(("place_on_layout", json!({"page":"M1","device":"-B2","x":7000,"y":400})));
    // 6. Routes -W1–-W3, with an entered allowance on -W1 and an installed length on -W2.
    let w1 = [(800.0, 1300.0), (4000.0, 1300.0), (4000.0, 2200.0), (6600.0, 2200.0), (6600.0, 1400.0)];
    let w2 = [(800.0, 1100.0), (1100.0, 1100.0), (1100.0, 415.0), (1500.0, 415.0)];
    let w3 = [(800.0, 1050.0), (1050.0, 1050.0), (1050.0, 250.0), (7030.0, 250.0), (7030.0, 400.0)];
    for (cable, points) in [("-W1", &w1[..]), ("-W2", &w2[..]), ("-W3", &w3[..])] {
        ops.push(("set_cable_route", json!({"cable":cable,"page":"M1","points":pts(points)})));
    }
    ops.push(("set_cable_lengths", json!({"cable":"-W1","allowance":"1500"})));
    ops.push(("set_cable_lengths", json!({"cable":"-W2","installed":"1800"})));
    edit(root, &ops).unwrap();
    // A person verifies the geometry entered (safety products' data always needs it).
    let mut verify: Vec<(&str, Value)> = Vec::new();
    for number in seen.iter().chain(["EX-ENC-6080".to_owned(), "EX-ENDSTOP".to_owned()].iter()) {
        verify.push(("verify_product", json!({"product":number,"fields":"all"})));
    }
    edit(root, &verify).unwrap();
    let p = ecad_project::load(root).unwrap();
    let (l1, l2, m1) = (page_named(&p, "L1"), page_named(&p, "L2"), page_named(&p, "M1"));

    // Numerical geometry: every cabinet device's outline is its products' size.
    for i in p.panel_items_on(l1) {
        if let PanelItemKind::Device { device } = i.kind {
            let ((w, h), known) = p.device_size(device);
            assert!(known, "{} has a product size", p.full_designation(device));
            let r = p.layout_rect(i);
            assert!((r.width() - w).abs() < 1e-9 && (r.height() - h).abs() < 1e-9);
            assert!(p.mounting_rail(i).is_some(), "{} on a rail", p.full_designation(device));
        }
    }
    let s1 = p.device_by_tag("-S1").unwrap().id;
    let s1_item = p.panel_item_of(s1).unwrap();
    assert_eq!(p.layout_rect(s1_item).min, Point::new(100.0, 500.0));
    let cut = p.cutout_rect(s1_item, p.device_cutout(s1).unwrap());
    assert!((cut.min.x - 103.75).abs() < 1e-9 && (cut.max.y - 526.25).abs() < 1e-9, "{cut:?}");
    let s0 = p.device_by_tag("-S0").unwrap().id;
    let s0_cut = p.cutout_rect(p.panel_item_of(s0).unwrap(), p.device_cutout(s0).unwrap());
    assert!((s0_cut.min.y - (550.0 - 24.0 - 1.6)).abs() < 1e-9, "the mounting hole extends the cut-out: {s0_cut:?}");
    for page in [l1, l2, m1] {
        let f = findings(&p, page);
        assert!(f.iter().all(|f| !f.blocking), "{f:#?}");
        assert!(!rules(&f).contains("layout-clearance") && !rules(&f).contains("panel-overlap"), "{f:#?}");
    }
    assert!(!rules(&findings(&p, m1)).contains("route-incomplete"), "{:#?}", findings(&p, m1));
    // 6. Lengths against independently calculated expected ranges.
    let cab = Point::new(200.0, 1000.0);
    for (tag, points, allowance, end) in [
        ("-W1", &w1[..], 1500.0, Point::new(6500.0, 1200.0)),
        ("-W2", &w2[..], 0.0, Point::new(1500.0, 400.0)),
        ("-W3", &w3[..], 0.0, Point::new(7000.0, 400.0)),
    ] {
        let cable = p.cables.values().find(|c| c.tag == tag).unwrap().id;
        let l = p.cable_length(cable);
        assert_eq!(l.state, "calculated", "{tag}: {}", l.why);
        let expected = len(points);
        assert!((l.route.unwrap() - expected).abs() < 1e-6, "{tag}: {l:?} vs {expected}");
        // No shorter than the straight gap between the outlines, no longer than twice the
        // Manhattan distance between the corners they start from.
        let straight = ((end.x - cab.x - 600.0).max(0.0))
            .hypot((end.y - cab.y - 800.0).max(0.0).max(cab.y - end.y - 30.0).max(0.0));
        let manhattan = (end.x - cab.x).abs() + (end.y - cab.y).abs();
        assert!(l.route.unwrap() >= straight && l.route.unwrap() <= 2.0 * manhattan, "{tag}: {l:?}");
        assert!((l.total.unwrap() - expected - allowance).abs() < 1e-6);
    }
    let w2_id = p.cables.values().find(|c| c.tag == "-W2").unwrap().id;
    assert_eq!(p.cable_length(w2_id).installed, Some(1800.0), "entered, never calculated");
    assert_eq!(
        [7500.0, 1385.0, 7180.0]
            .iter()
            .zip([&w1[..], &w2[..], &w3[..]])
            .filter(|(e, pts)| (len(pts) - **e).abs() < 1e-9)
            .count(),
        3,
        "hand-calculated: 3200+900+2600+800, 300+685+400, 250+800+5980+150"
    );
    // Rendering evidence: the door drawing carries the cut-outs' dimensions; the machine the
    // route lengths.
    let door_dxf = ecad_view::page_dxf(&p, l2).unwrap();
    // Cut-out sizes (Ø written as DXF's %%c or a Unicode escape), centre ordinates and the
    // overall size: S1's centre is 115 from the left, 515 from the bottom.
    let has = |s: &str| door_dxf.lines().any(|l| l.trim() == s);
    assert!(door_dxf.contains("22,5"), "cut-out size drawn");
    assert!(has("115") && has("515") && has("600") && has("800"), "door dimensions drawn");
    let machine_dxf = ecad_view::page_dxf(&p, m1).unwrap();
    assert!(machine_dxf.contains("-W1 9 m") && machine_dxf.contains("-W2 1,39 m"), "route lengths drawn");

    // 7. Save, reopen and establish the original baseline.
    assert_eq!(ecad_project::format_of(root).unwrap(), ecad_project::FORMAT_LAYOUTS);
    let reopened = ecad_project::load(root).unwrap();
    assert_eq!(reopened, p, "deterministic save and load");
    let gate = ecad_editor::documents::release(&p, Some(root));
    assert!(gate.releasable(), "{}", gate.summary());
    let (release0, _) = initial_as_built(root);
    let original_positions = positions(&p);
    let original_items = p.panel_items.clone();
    let original_pages: BTreeMap<PathBuf, Vec<u8>> =
        engineering_files(root).into_iter().filter(|(f, _)| f.starts_with("pages")).collect();

    // 8. Open a package and add the second drive and sensors through the M13 workflow, in their
    // locations; the new products have sizes and clearances from the fixture.
    lifecycle::open_package(root, &person(), "Second drive and sensors", "Retrofit").unwrap();
    let mut scratch = ecad_project::load(root).unwrap();
    let mut calls = Vec::new();
    let [drive, first, second] = retrofit::extension(&mut scratch, &mut calls);
    calls.push(OpCall { op: "generate_circuit_schematic".into(), args: json!({"section":"=CONV2"}) });
    let mut ops: Vec<(&str, Value)> = calls.iter().map(|c| (c.op.as_str(), c.args.clone())).collect();
    let tag = |d: DeviceId| scratch.devices[&d].tag.clone();
    let (protector, contactor, motor) =
        (drive.device_id("protector"), drive.device_id("forward"), drive.device_id("motor"));
    let (b3, b4) = (first.device_id("sensor"), second.device_id("sensor"));
    let assign =
        [(protector, "+CAB.P"), (contactor, "+CAB.P"), (motor, "+CONV.DRV"), (b3, "+CONV.IN"), (b4, "+CONV.OUT")];
    let assign: Vec<(String, &str)> = assign.iter().map(|(d, l)| (tag(*d), *l)).collect();
    for (t, l) in &assign {
        ops.push(("assign_device", json!({"tag":t,"location":l})));
    }
    let geometry = [
        ("EX-PROTECTOR-16", "45", "90", "top=30 bottom=30 right=10"),
        ("EX-CONTACTOR-R", "45", "80", "top=30 bottom=30"),
        ("EX-MOTOR-055", "250", "200", ""),
        ("EX-PHOTOELECTRIC-R", "60", "30", ""),
        ("EX-PHOTOELECTRIC-R2", "60", "30", ""),
    ];
    for (number, w, h, c) in geometry {
        ops.push(("edit_product", json!({"product":number,"field":"width","value":w})));
        ops.push(("edit_product", json!({"product":number,"field":"height","value":h})));
        if !c.is_empty() {
            ops.push(("edit_product", json!({"product":number,"field":"clearances","value":c})));
        }
    }
    edit(root, &ops).unwrap();
    let extended = ecad_project::load(root).unwrap();
    // New equipment goes into "not placed yet", each with the layout it belongs on.
    let not_placed: BTreeMap<DeviceId, Option<PageId>> = extended.not_placed().into_iter().collect();
    assert_eq!(not_placed.get(&protector), Some(&Some(l1)));
    assert_eq!(not_placed.get(&contactor), Some(&Some(l1)));
    assert_eq!(not_placed.get(&motor), Some(&Some(m1)));
    assert_eq!(not_placed.get(&b3), Some(&Some(m1)));

    // 9–10. It can't fit on the original plate: plate-full, and nothing original moved.
    let f = findings(&extended, l1);
    let full = f.iter().find(|f| f.rule == "plate-full").unwrap_or_else(|| panic!("{f:#?}"));
    assert!(full.blocking && full.devices.contains(&protector) && full.devices.contains(&contactor), "{full:#?}");
    for (d, at) in &original_positions {
        assert_eq!(positions(&extended).get(d), Some(at), "{} kept its place", extended.full_designation(*d));
    }
    let gate = ecad_editor::documents::release(&extended, Some(root));
    assert!(gate.blocking.iter().any(|b| b.rule == "plate-full"), "{}", gate.summary());
    // The explicit placement proposes nothing for L1 and refuses with the reason.
    let (plan, refused) = extended.placement_plan(Some(&[l1].into()));
    assert!(plan.is_empty() && refused.iter().any(|(d, _, why)| *d == protector && why.starts_with("needs")));

    // 11. rail-full on its own: the contactor pushed onto the end of a rail (a scratch copy).
    {
        let mut q = extended.clone();
        let rail = q.panel_items_on(l1).into_iter().find(|i| i.kind == PanelItemKind::Rail).unwrap().clone();
        let r = q.layout_rect(&rail);
        let l = registry::lower(
            &q,
            "place_on_layout",
            &json!({"page":"L1","device":tag(contactor),"x":r.max.x - 20.0,"y":r.centre().y - 40.0}),
        )
        .unwrap();
        q.apply(ecad_model::Command::Batch(l.commands)).unwrap();
        let f = findings(&q, l1);
        let rf = f.iter().find(|f| f.rule == "rail-full").unwrap_or_else(|| panic!("{f:#?}"));
        assert!(rf.items.contains(&rail.id) && rf.blocking);
    }

    // 14 (first part). A person adds a DIN rail in the free plate area right of the compact
    // second row: nothing original moves.
    let lower_end = ends[1].min(ends[0]);
    let (row, centre) = if ends[1] <= ends[0] { (1, rails[1].1) } else { (0, rails[0].1) };
    let _ = row;
    let new_x = lower_end + 20.0;
    let new_len = 540.0 - new_x;
    assert!(new_len >= 120.0, "room for a new rail: {new_len}");
    edit(root, &[("add_rail", json!({"page":"L1","x":new_x,"y":centre - 17.5,"length":new_len}))]).unwrap();
    // 12. The protector on it, then the contactor inside the protector's right clearance.
    edit(
        root,
        &[
            ("place_on_layout", json!({"page":"L1","device":tag(protector),"x":new_x + 5.0,"y":centre - 45.0})),
            (
                "place_on_layout",
                json!({"page":"L1","device":tag(contactor),"x":new_x + 5.0 + 45.0 + 5.0,"y":centre - 40.0}),
            ),
        ],
    )
    .unwrap();
    let placed = ecad_project::load(root).unwrap();
    let f = findings(&placed, l1);
    let clearance = f.iter().find(|f| f.rule == "layout-clearance").unwrap_or_else(|| panic!("{f:#?}"));
    assert!(
        !clearance.blocking
            && clearance.message.contains(&tag(contactor))
            && clearance.message.contains(&tag(protector))
    );
    assert!(!rules(&f).contains("plate-full"), "{f:#?}");

    // 13. Existing positions, identifiers, connectivity and unaffected schematic pages unchanged.
    for (d, at) in &original_positions {
        assert_eq!(positions(&placed).get(d), Some(at));
    }
    for (id, item) in &original_items {
        if !matches!(item.kind, PanelItemKind::Rail) {
            assert_eq!(placed.panel_items.get(id), Some(item), "original layout item kept");
        }
    }
    for (id, d) in &p.devices {
        assert_eq!(placed.devices[id].tag, d.tag);
    }
    for (id, t) in &p.terminals {
        assert_eq!(placed.terminals[id].designation, t.designation);
    }
    for (id, c) in &p.cables {
        assert_eq!(placed.cables[id].tag, c.tag);
    }
    let original_net = p.netlist();
    for net in &original_net.nets {
        assert!(
            placed.netlist().nets.iter().any(|n| net.endpoints.iter().all(|e| n.endpoints.contains(e))),
            "original connectivity kept"
        );
    }
    for (file, bytes) in &original_pages {
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let id = p.pages.keys().copied().find(|id| id.0.to_string() == stem);
        if id.is_some_and(|id| !placed.panels.contains_key(&id) && p.pages.contains_key(&id)) {
            assert_eq!(&std::fs::read(root.join(file)).unwrap(), bytes, "schematic page {file:?} unchanged");
        }
    }

    // 14. Resolve explicitly: the contactor moved out of the clearance (it is new; nothing
    // original moves); the field equipment placed; the new cables routed.
    edit(root, &[("move_layout_item", json!({"item":tag(contactor),"x":new_x + 5.0 + 45.0 + 15.0}))]).unwrap();
    let mut ops: Vec<(&str, Value)> = vec![
        ("place_on_layout", json!({"page":"M1","device":tag(motor),"x":6500,"y":2400})),
        ("place_on_layout", json!({"page":"M1","device":tag(b3),"x":2500,"y":2700})),
        ("place_on_layout", json!({"page":"M1","device":tag(b4),"x":7300,"y":2700})),
    ];
    let q = ecad_project::load(root).unwrap();
    let new_cables: Vec<(String, ecad_model::CableId)> =
        q.cables.values().filter(|c| !p.cables.contains_key(&c.id)).map(|c| (c.tag.clone(), c.id)).collect();
    assert_eq!(new_cables.len(), 3, "{new_cables:?}");
    let ends_of = |c: ecad_model::CableId| q.cable_devices(c);
    let mut routes = Vec::new();
    for (cable_tag, id) in &new_cables {
        let devices = ends_of(*id);
        let target = if devices.contains(&motor) {
            vec![(800.0, 1700.0), (6600.0, 1700.0), (6600.0, 2400.0)]
        } else if devices.contains(&b3) {
            vec![(800.0, 1750.0), (2530.0, 1750.0), (2530.0, 2700.0)]
        } else {
            assert!(devices.contains(&b4), "{cable_tag}: {devices:?}");
            vec![(800.0, 1780.0), (7330.0, 1780.0), (7330.0, 2700.0)]
        };
        routes.push((cable_tag.clone(), *id, len(&target)));
        ops.push(("set_cable_route", json!({"cable":cable_tag,"page":"M1","points":pts(&target)})));
    }
    edit(root, &ops).unwrap();
    let resolved = ecad_project::load(root).unwrap();
    for page in [l1, l2, m1] {
        let f = findings(&resolved, page);
        assert!(
            !f.iter().any(|f| f.blocking || f.rule == "layout-clearance" || f.rule == "route-incomplete"),
            "{f:#?}"
        );
    }
    for (d, at) in &original_positions {
        assert_eq!(positions(&resolved).get(d), Some(at), "no original equipment moved, ever");
    }
    for (cable_tag, id, expected) in &routes {
        let l = resolved.cable_length(*id);
        assert!((l.route.unwrap() - expected).abs() < 1e-6, "{cable_tag}: {l:?}");
    }

    // 15. BOM, cable documentation and the engineering change report.
    let bom = ecad_reports::bom(&resolved);
    for (number, qty) in
        [("EX-PROTECTOR-16", 1), ("EX-CONTACTOR-R", 1), ("EX-MOTOR-055", 1), ("EX-ENC-6080", 1), ("EX-ENDSTOP", 2)]
    {
        assert!(bom.iter().any(|r| r.number == number && r.quantity == qty), "{number} x{qty} on the BOM");
    }
    let lengths = ecad_reports::csv(&resolved, "cable-lengths").unwrap().unwrap();
    assert!(lengths.contains("-W1,calculated,7.50,1.50,9.00,,"), "{lengths}");
    assert!(lengths.contains("-W2,calculated,1.39,,1.39,1.80,"), "{lengths}");
    for (cable_tag, _, expected) in &routes {
        assert!(lengths.contains(&format!("{cable_tag},calculated,{:.2}", expected / 1000.0)), "{lengths}");
    }
    assert!(ecad_reports::all_csv(&resolved).unwrap().iter().any(|(n, _)| *n == "cable-lengths.csv"));
    let (_, baseline) = lifecycle::load_baseline(root, &release0).unwrap();
    let sources = ecad_editor::report::Sources { from: "original".into(), to: "retrofit".into(), ..Default::default() };
    let report = ecad_editor::report::change_report(&baseline, &resolved, &sources, &Quiet).unwrap();
    let physical: Vec<String> = report.physical.iter().map(|l| l.what.clone()).collect();
    for t in [tag(protector), tag(contactor)] {
        assert!(
            physical.iter().any(|w| w
                == &format!("mount {} on plate L1", resolved.full_designation(resolved.device_by_tag(&t).unwrap().id))),
            "{physical:#?}"
        );
    }
    for (cable_tag, _, _) in &routes {
        assert!(physical.iter().any(|w| w.starts_with(&format!("route cable {cable_tag} ("))), "{physical:#?}");
    }
    assert!(!physical.iter().any(|w| w.starts_with("move ")), "nothing relocated: {physical:#?}");

    // 16. Byte-exact undo and redo of a layout edit in the app; deterministic persistence;
    // baseline restoration; an interrupted save recovers.
    let before = engineering_files(root);
    let mut session = ecad_editor::session::Session::open(root).unwrap();
    session.handle(ecad_editor::session::UiEvent::LayoutOp {
        op: "move_layout_item".into(),
        args: json!({"item":tag(contactor),"x":new_x + 70.0}),
    });
    session.handle(ecad_editor::session::UiEvent::Save);
    let moved = engineering_files(root);
    assert_ne!(moved, before);
    session.handle(ecad_editor::session::UiEvent::Key { key: ecad_editor::KeyName::Undo });
    session.handle(ecad_editor::session::UiEvent::Save);
    assert_eq!(
        engineering_files(root)
            .into_iter()
            .filter(|(f, _)| f.starts_with("pages") || f.ends_with("cable-routes.json"))
            .collect::<Vec<_>>(),
        before
            .iter()
            .filter(|(f, _)| f.starts_with("pages") || f.ends_with("cable-routes.json"))
            .cloned()
            .collect::<Vec<_>>(),
        "undo restores the bytes"
    );
    session.handle(ecad_editor::session::UiEvent::Key { key: ecad_editor::KeyName::Redo });
    session.handle(ecad_editor::session::UiEvent::Save);
    assert_eq!(ecad_project::load(root).unwrap(), {
        let mut q = resolved.clone();
        let mut it = q.panel_item_of(contactor).unwrap().clone();
        it.at.x = new_x + 70.0;
        q.apply(ecad_model::Command::UpdatePanelItem(it)).unwrap();
        q
    });
    drop(session);
    let copy = tempfile::tempdir().unwrap();
    let now = ecad_project::load(root).unwrap();
    ecad_project::save(&now, copy.path()).unwrap();
    let again = tempfile::tempdir().unwrap();
    ecad_project::save(&ecad_project::load(copy.path()).unwrap(), again.path()).unwrap();
    for f in ["cable-routes.json", "parts.json"] {
        if copy.path().join(f).exists() {
            assert_eq!(
                std::fs::read(copy.path().join(f)).unwrap(),
                std::fs::read(again.path().join(f)).unwrap(),
                "{f} deterministic"
            );
        }
    }
    let (_, restored) = lifecycle::load_baseline(root, &release0).unwrap();
    assert_eq!(restored.panel_items, original_items, "the original baseline restores the original layout");
    assert_eq!(restored.cable_routes, p.cable_routes);
    // An interrupted save of a re-route recovers the committed or the new state, nothing between.
    let committed = ecad_project::load(root).unwrap();
    let mut changed = committed.clone();
    let w1_id = changed.cables.values().find(|c| c.tag == "-W1").unwrap().id;
    let mut route = changed.cable_routes[&w1_id].clone();
    route.points[2] = Point::new(4000.0, 2300.0);
    route.points[3] = Point::new(6600.0, 2300.0);
    changed.apply(ecad_model::Command::SetCableRoute { cable: w1_id, route: Some(Box::new(route)) }).unwrap();
    let before_save = files(root);
    ecad_project::save(&changed, root).unwrap();
    documentation::interrupted_save_of(&before_save, &files(root), &committed, &changed, "cable-routes.json");
    assert_eq!(changed.netlist(), committed.netlist(), "re-routing never changes connectivity");
    let _ = (LayoutKind::Plate, release0);
}
