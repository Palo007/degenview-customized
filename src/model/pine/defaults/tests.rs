use super::*;

fn sample() -> ScriptDefault {
    ScriptDefault {
        inputs: HashMap::from([("len".to_owned(), StoredInput::Int(21))]),
        style: HashMap::from([("plot.0.color".to_owned(), "#ff0000".to_owned())]),
    }
}

#[test]
fn a_default_round_trips_through_json() {
    let mut defaults = PineDefaults::default();
    defaults.set("rsi", sample());
    let json = serde_json::to_string(&defaults).unwrap();
    let back: PineDefaults = serde_json::from_str(&json).unwrap();
    assert_eq!(back, defaults);
    assert_eq!(back.get("rsi"), Some(&sample()));
    assert!(back.get("other").is_none());
}

#[test]
fn set_replaces_and_remove_reports() {
    let mut defaults = PineDefaults::default();
    assert!(!defaults.remove("rsi"));
    defaults.set("rsi", sample());
    defaults.set("rsi", ScriptDefault::default());
    assert_eq!(defaults.get("rsi"), Some(&ScriptDefault::default()));
    assert!(defaults.remove("rsi"));
    assert!(defaults.is_empty());
}

#[test]
fn missing_fields_read_as_no_overrides() {
    let defaults: PineDefaults = serde_json::from_str(r#"{"rsi":{}}"#).unwrap();
    assert_eq!(defaults.get("rsi"), Some(&ScriptDefault::default()));
}
