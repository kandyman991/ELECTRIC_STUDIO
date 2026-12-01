//! M13: engineering-only resource allocation is deterministic and review-only.
#![allow(clippy::unwrap_used)]
use ecad_editor::{
    change::{self, Actor, OpCall},
    registry,
};
use ecad_model::{Command, DeviceId, Identifier, Record};
use ecad_project::state::{self, Quiet};
use serde_json::json;

#[test]
fn allocations_require_explicit_reservations_and_review() {
    let mut p = ecad_model::conveyor::conveyor().unwrap();
    let strip = p.device_by_tag("-X2").unwrap().id;
    let card = p.device_by_tag("-A1").unwrap().id;
    let designation = p.allocate_terminal_number(strip).unwrap();
    let address = Identifier::Address { address: "I2.0".into() };
    let slot = Identifier::Terminal { device: strip, designation: designation.clone() };
    p.apply(Command::Reserve(vec![Record::new(address.clone(), "extension"), Record::new(slot.clone(), "extension")]))
        .unwrap();
    let original = p.clone();
    let id = DeviceId::from_u128(0xa110).0;
    let terminal_args = json!({"strip":"-X2","id":id,"designation":designation,"consume_reserved":"yes"});
    let channel_args = json!({"card":"-A1","id":DeviceId::from_u128(0xa111).0,"kind":"DI","address":"%i02.0","symbol":"ExtensionInput","consume_reserved":"yes"});
    for (op, args, wrong_device_field, wrong_device) in [
        ("allocate_terminal_group", terminal_args.clone(), "strip", "-A1"),
        ("allocate_plc_channel", channel_args.clone(), "card", "-X2"),
    ] {
        let mut no = args.clone();
        no["consume_reserved"] = json!("no");
        assert!(registry::lower(&p, op, &no).is_err());
        let mut wrong = args.clone();
        wrong[wrong_device_field] = json!(wrong_device);
        assert!(registry::lower(&p, op, &wrong).is_err());
        let mut nil = args.clone();
        nil["id"] = json!("00000000-0000-0000-0000-000000000000");
        assert!(registry::lower(&p, op, &nil).is_err());
        let plan = registry::lower(&p, op, &args).unwrap();
        assert_eq!(registry::lower(&p, op, &args).unwrap(), plan);
        let before = p.clone();
        let inverse = p.apply(Command::Batch(plan.commands)).unwrap();
        assert!(registry::lower(&p, op, &args).is_err());
        assert_eq!(p.functions, before.functions);
        assert_eq!(p.connections, before.connections);
        assert_eq!(p.devices, before.devices);
        let redo = p.apply(inverse).unwrap();
        assert_eq!(p, before);
        p.apply(redo).unwrap();
    }
    assert!(!p.numbering.reserved.contains_key(&slot));
    assert!(!p.numbering.reserved.contains_key(&address));
    assert_eq!(p.terminals.len(), original.terminals.len() + 3);
    let mut mismatch = channel_args.clone();
    mismatch["kind"] = json!("DO");
    assert!(registry::lower(&original, "allocate_plc_channel", &mismatch).is_err());
    let mut unreserved = channel_args.clone();
    unreserved["address"] = json!("I3.0");
    assert!(registry::lower(&original, "allocate_plc_channel", &unreserved).is_err());
    let mut exhausted = original.clone();
    exhausted.apply(Command::SetCapacity { device: card, capacity: Some(1) }).unwrap_err();
    let tmp = tempfile::tempdir().unwrap();
    ecad_project::save(&original, tmp.path()).unwrap();
    let actor = Actor::Assistant { client: "test".into(), client_version: "1".into(), session: "m13".into() };
    let cli = Actor::Cli { user: "ci".into(), host: "h".into(), command: "ecad".into(), version: "0".into() };
    let proposal = change::prepare(
        &original,
        state::committed(tmp.path()).unwrap(),
        actor.clone(),
        "Allocate extension",
        "",
        vec![
            OpCall { op: "allocate_terminal_group".into(), args: terminal_args.clone() },
            OpCall { op: "allocate_plc_channel".into(), args: channel_args.clone() },
        ],
    )
    .unwrap();
    let impact = change::preview(&original, &proposal, &Quiet).unwrap();
    assert!(change::check_confirmations(&proposal, &impact, Default::default()).is_err());
    change::save_proposal(tmp.path(), &proposal).unwrap();
    assert!(
        change::issue_cli_approval(
            tmp.path(),
            &proposal.id,
            &proposal.hash(),
            change::Confirmations { global: true, safety: true },
            actor
        )
        .is_err()
    );
    for (op, args) in [("allocate_terminal_group", terminal_args), ("allocate_plc_channel", channel_args)] {
        assert!(
            change::automate(tmp.path(), op, &args, true, cli.clone())
                .unwrap_err()
                .contains("outside any automation scope")
        );
    }
    assert_eq!(ecad_project::load(tmp.path()).unwrap(), original);
}
