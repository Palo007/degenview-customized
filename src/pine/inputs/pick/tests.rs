use super::*;
use crate::pine::compiler::{self, NoLibraries};
use crate::pine::syntax::token::Limits;

fn plan(body: &str) -> Plan {
    let source = format!("//@version=6\nindicator(\"T\")\n{body}");
    let program = compiler::compile(&source, Limits::default(), &NoLibraries);
    assert!(program.is_valid(), "{:?}", program.diagnostics);
    Plan::of(&program.input_schema)
}

#[test]
fn a_confirm_time_and_price_on_one_inline_are_one_point() {
    let plan = plan(
        "t = input.time(timestamp(\"2024-01-01\"), \"Pivot\", confirm = true, inline = \"p\")\n\
         p = input.price(100, \"Level\", confirm = true, inline = \"p\")\n",
    );
    assert_eq!(plan.steps.len(), 1);
    let step = &plan.steps[0];
    assert_eq!(step.want, Want::Point);
    assert_eq!(step.title, "Pivot");
    assert_eq!(step.time.as_deref(), Some("t"));
    assert_eq!(step.price.as_deref(), Some("p"));
    assert!(step.time_default.is_some());
    assert_eq!(step.price_default, Some(100.0));
    assert!(!plan.opens_settings);
}

#[test]
fn inputs_on_their_own_are_asked_in_declaration_order() {
    let plan = plan(
        "p = input.price(100, \"P\", confirm = true)\n\
         t = input.time(timestamp(\"2024-01-01\"), \"T\", confirm = true)\n",
    );
    let wants: Vec<Want> = plan.steps.iter().map(|s| s.want).collect();
    assert_eq!(wants, [Want::Price, Want::Time]);
}

#[test]
fn inputs_without_confirm_are_not_asked() {
    let plan =
        plan("t = input.time(timestamp(\"2024-01-01\"), \"T\")\np = input.price(1, \"P\")\n");
    assert!(plan.steps.is_empty());
    assert!(!plan.opens_settings);
}

#[test]
fn confirm_false_is_not_interactive() {
    let plan = plan("t = input.time(timestamp(\"2024-01-01\"), \"T\", confirm = false)\n");
    assert!(plan.steps.is_empty());
    assert!(!plan.opens_settings);
}

#[test]
fn a_confirm_bool_opens_the_settings() {
    let plan = plan("b = input.bool(true, \"X\", confirm = true)\n");
    assert!(plan.steps.is_empty());
    assert!(plan.opens_settings);
}

#[test]
fn extra_inputs_of_one_inline_stay_single() {
    let plan = plan(
        "a = input.time(timestamp(\"2024-01-01\"), \"A\", confirm = true, inline = \"a\")\n\
         b = input.time(timestamp(\"2024-02-01\"), \"B\", confirm = true, inline = \"a\")\n\
         p = input.price(5, \"P\", confirm = true, inline = \"a\")\n",
    );
    let wants: Vec<Want> = plan.steps.iter().map(|s| s.want).collect();
    assert_eq!(wants, [Want::Point, Want::Time]);
    assert_eq!(plan.steps[1].time.as_deref(), Some("b"));
}

#[test]
fn titles_fall_back_to_the_id() {
    let plan = plan(
        "t = input.time(timestamp(\"2024-01-01\"), confirm = true, tooltip = \"Choose a strong RESISTANCE level\")\n",
    );
    assert_eq!(plan.steps[0].title, "t");
    assert_eq!(
        plan.steps[0].tooltip.as_deref(),
        Some("Choose a strong RESISTANCE level")
    );
}

#[test]
fn current_prefers_an_override_of_the_right_shape() {
    let plan = plan("t = input.time(timestamp(\"2024-01-01\"), \"T\", confirm = true)\n");
    let step = &plan.steps[0];
    let mut overrides = HashMap::new();
    overrides.insert("t".to_owned(), InputValue::Int(42));
    assert_eq!(step.current(&overrides).0, Some(42));
    overrides.insert("t".to_owned(), InputValue::String("x".into()));
    assert_eq!(step.current(&overrides).0, step.time_default);
    assert_eq!(
        step.values(Some(7), None),
        vec![("t".to_owned(), InputValue::Int(7))]
    );
}
