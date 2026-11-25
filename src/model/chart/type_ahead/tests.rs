use super::TypeAhead;

#[test]
fn a_digit_starts_a_timeframe_with_everything_typed() {
    assert_eq!(TypeAhead::of("5"), Some(TypeAhead::Timeframe("5".into())));
    assert_eq!(TypeAhead::of("4h"), Some(TypeAhead::Timeframe("4h".into())));
    assert_eq!(TypeAhead::of("1D"), Some(TypeAhead::Timeframe("1D".into())));
}

#[test]
fn a_comma_opens_the_timeframe_picker_without_itself() {
    assert_eq!(
        TypeAhead::of(","),
        Some(TypeAhead::Timeframe(String::new()))
    );
    assert_eq!(
        TypeAhead::of(", 15"),
        Some(TypeAhead::Timeframe("15".into()))
    );
}

#[test]
fn a_letter_starts_a_symbol_search() {
    assert_eq!(TypeAhead::of("b"), Some(TypeAhead::Symbol("b".into())));
    assert_eq!(TypeAhead::of("USO"), Some(TypeAhead::Symbol("USO".into())));
    assert_eq!(TypeAhead::of("ä"), Some(TypeAhead::Symbol("ä".into())));
}

#[test]
fn spaces_punctuation_and_nothing_open_nothing() {
    for typed in ["", " ", " b", "/", ".", "-", "+", "\u{7f}"] {
        assert_eq!(TypeAhead::of(typed), None, "{typed:?}");
    }
}

#[test]
fn control_characters_are_left_out_of_the_text() {
    assert_eq!(
        TypeAhead::of("\u{8}15"),
        Some(TypeAhead::Timeframe("15".into()))
    );
}
