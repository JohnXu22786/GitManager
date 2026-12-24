use super::*;
use std::{collections::BTreeMap, io::Read};

fn sha256(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes).as_ref().iter()
        .map(|b| format!("{b:02x}")).collect()
}

#[test]
fn legacy_v2_store_and_backup_reopen_without_rewriting_old_identities() {
    const COMPRESSED: &[u8] = include_bytes!("store.json.gz");
    assert_eq!(sha256(COMPRESSED), "d0957036b04c1676b0f0339e7c91d3283b0a04033732963be50ef37f9e46ada7");
    let raw: BTreeMap<String, String> = serde_json::from_reader(
        flate2::read::GzDecoder::new(COMPRESSED).take(3_683_082)).unwrap();
    let tmp = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let original = tmp.path().join("old-store");
    std::fs::create_dir(&original).unwrap();
    // Only write the six original names from the committed checksum list.
    let checks = include_str!("SHA256SUMS");
    assert_eq!(checks.lines().count(), raw.len());
    for line in checks.lines() {
        let (sum, name) = line.split_once("  ").unwrap();
        assert!(name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.')));
        assert!(name == "CURRENT" || name.starts_with("extension-") || name.starts_with("object-"));
        let bytes = raw[name].as_bytes();
        assert_eq!(sha256(bytes), sum);
        std::fs::write(original.join(name), bytes).unwrap();
    }
    let reopened = ProductStore::open(&original).unwrap();
    let snapshot = reopened.load().unwrap();
    assert_eq!(snapshot.revision, 10);
    assert_eq!(snapshot.active_revision.as_str(), "f2afffe1ac21b17b2505687f5257e8a5ed2bf620f84b2390fe4e5897b5a513a1");
    let owned = snapshot.owned_scope().unwrap();
    assert_eq!(owned.layers.len(), 1);
    assert_eq!(owned.layers.keys().next().unwrap().as_str(), "566924b844cc603e6ea1d26f0ee33310dcf609ff777b8b46e8d14a3ec0beb5f5");
    assert_eq!(owned.compositions.len(), 1);
    assert_eq!(owned.compositions.keys().next().unwrap().as_str(), "d0c1ce60ac25e8c001eb0d75cc46e2335bd0ce89f4096e0e8626785d02ca598f");
    assert!(!reopened.runtime_view().unwrap().history.results.is_empty());
    let archive = product_backup::VerifiedBackup::capture(&reopened).unwrap();
    let decoded = product_backup::VerifiedBackup::from_bytes(&archive.to_bytes().unwrap()).unwrap();
    assert_eq!(decoded.snapshot(), &snapshot);
    let recent = product_locations::RecentTools::open(tmp.path()).unwrap();
    let dest = tmp.path().join("restored");
    assert!(decoded.recover_tool(&dest, &recent, 1).unwrap().registration.is_ok());
    assert_eq!(product_backup::open_verified(&dest, None).unwrap().store.load().unwrap(), snapshot);
    for (name, bytes) in raw {
        assert_eq!(std::fs::read(original.join(name)).unwrap(), bytes.as_bytes());
    }
}
