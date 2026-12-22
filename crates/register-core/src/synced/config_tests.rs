use serde_json::{Value, json};

use super::*;
use crate::synced::released::{Refused, read_config, read_record};

fn written() -> Value {
    json!({
        "format": 2,
        "kind": "synced_folder",
        "register": "01JEMQ5Z1V8QK3D2W6X9Y4T7BN",
        "name": "Studio",
        "service": "icloud_drive",
        "shared_folder": "/shared/Studio",
        "working_folder": "/music/Studio",
        "member": {"id": "01JEMQ5Z1V8QK3D2W6X9Y4T7BP", "name": "Alex"},
        "computer": "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85",
        "location": {"provider": "gcs", "bucket": ""}
    })
}

#[test]
fn config_wire_format_is_stable() {
    let config: SyncedConfig = serde_json::from_value(written()).unwrap();

    assert_eq!(config.service, SyncService::IcloudDrive);
    assert_eq!(serde_json::to_value(&config).unwrap(), written());
}

#[test]
fn released_versions_ask_for_a_newer_one() {
    let config: SyncedConfig = serde_json::from_value(written()).unwrap();
    let config = serde_json::to_vec(&config).unwrap();
    assert_eq!(read_config(&config), Err(Refused::NewerFormat));

    let mut without_location = written();
    without_location.as_object_mut().unwrap().remove("location");
    let without_location = serde_json::to_vec(&without_location).unwrap();
    assert_eq!(read_config(&without_location), Err(Refused::ConfigInvalid));

    let record = r#"{"format": 2, "kind": "synced_folder", "id": "01JEMQ5Z1V8QK3D2W6X9Y4T7BN", "name": "Studio"}"#;
    assert_eq!(read_record(record.as_bytes()), Err(Refused::NewerFormat));
}
