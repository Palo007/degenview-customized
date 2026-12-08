use super::*;
use crate::pine::compiler::program::{InputControl, InputValue};
use crate::pine::syntax::token::ValueType;

fn def(id: &str, group: Option<&str>, inline: Option<&str>, tip: Option<&str>) -> InputDefinition {
    InputDefinition {
        id: id.into(),
        kind: ValueType::Int,
        control: InputControl::Standard,
        default_value: InputValue::Int(1),
        title: None,
        tooltip: tip.map(str::to_owned),
        group: group.map(str::to_owned),
        inline: inline.map(str::to_owned),
        confirm: false,
        min_value: None,
        max_value: None,
        step: None,
        options: None,
        option_titles: None,
        display: crate::pine::outputs::DISPLAY_ALL,
        active: None,
    }
}

fn ids(section: &Section<'_>) -> Vec<Vec<String>> {
    section
        .lines
        .iter()
        .map(|l| l.inputs.iter().map(|i| i.id.clone()).collect())
        .collect()
}

#[test]
fn ungrouped_inputs_are_one_section_with_inline_lines() {
    let schema = InputSchema {
        inputs: vec![
            def("a", None, Some("x"), None),
            def("b", None, None, None),
            def("c", None, Some("x"), None),
        ],
    };
    let s = sections(&schema);
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].title, None);
    assert_eq!(ids(&s[0]), [vec!["a", "c"], vec!["b"]]);
}

#[test]
fn interleaved_groups_keep_first_appearance_order() {
    let schema = InputSchema {
        inputs: vec![
            def("a", Some("B"), None, None),
            def("b", Some("A"), None, None),
            def("c", Some("B"), None, None),
        ],
    };
    let s = sections(&schema);
    assert_eq!(s[0].title, Some("B"));
    assert_eq!(s[1].title, Some("A"));
    assert_eq!(ids(&s[0]), [vec!["a"], vec!["c"]]);
}

#[test]
fn the_same_inline_id_in_two_groups_stays_split() {
    let schema = InputSchema {
        inputs: vec![
            def("a", Some("G1"), Some("x"), None),
            def("b", Some("G2"), Some("x"), None),
        ],
    };
    let s = sections(&schema);
    assert_eq!(s.len(), 2);
    assert_eq!(s[0].lines.len(), 1);
    assert_eq!(s[1].lines.len(), 1);
}

#[test]
fn the_tooltip_is_the_last_one_on_the_line() {
    let schema = InputSchema {
        inputs: vec![
            def("a", None, Some("x"), Some("first")),
            def("b", None, Some("x"), Some("second")),
            def("c", None, Some("x"), None),
        ],
    };
    assert_eq!(sections(&schema)[0].lines[0].tooltip, Some("second"));
}

#[test]
fn an_empty_schema_has_no_sections() {
    assert!(sections(&InputSchema::default()).is_empty());
}
