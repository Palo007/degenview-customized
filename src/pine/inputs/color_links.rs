//! Which plots an `input.color` colours: the plots whose `color` argument is that input (or a
//! ternary of it, or `color.new` of it). The Inputs tab shows the stroke controls of those plots
//! next to the colour. Pure: it reads the program's statements and input schema.

use crate::pine::compiler::is_named_constant;
use crate::pine::compiler::program::{InputSchema, InputValue};
use crate::pine::outputs::style_overrides::StyleKind;
use crate::pine::syntax::ast::{Argument, Expression, Literal, Statement};
use crate::pine::syntax::traversal;
use std::collections::HashSet;

/// One colour input feeding one `plot()` or `hline()` call.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ColorLink {
    pub input: String,
    pub kind: StyleKind,
    /// The call's site, which is the output's id in a running session.
    pub output_id: usize,
}

/// The links of `statements`. An input is a colour input when its default is a colour and the
/// script never reassigns it; only top-level calls count (Pine allows plots nowhere else).
#[allow(dead_code)] // L1: fork feature not wired back yet (see handoff)
pub fn color_links(statements: &[Statement], schema: &InputSchema) -> Vec<ColorLink> {
    let assigned = traversal::assigned_names(statements);
    let inputs: HashSet<&str> = schema
        .inputs
        .iter()
        .filter(|input| matches!(input.default_value, InputValue::Color(_)))
        .map(|input| input.id.as_str())
        .filter(|id| !assigned.contains(*id))
        .collect();
    let mut links = Vec::new();
    if inputs.is_empty() {
        return links;
    }
    for statement in statements {
        let call = match statement {
            Statement::Expression(call) => call,
            Statement::Declaration { value, .. } => value,
            _ => continue,
        };
        let Expression::Call {
            name,
            arguments,
            site,
            ..
        } = call
        else {
            continue;
        };
        let kind = match name.as_str() {
            "plot" => StyleKind::Plot,
            "hline" => StyleKind::Hline,
            _ => continue,
        };
        let Some(color) = color_argument(arguments) else {
            continue;
        };
        let mut leaves = Vec::new();
        if !collect(color, &inputs, &mut leaves) {
            continue;
        }
        for input in leaves {
            links.push(ColorLink {
                input,
                kind,
                output_id: *site,
            });
        }
    }
    links
}

/// The `color` argument: the one named so, else the third positional.
#[allow(dead_code)] // L1: fork feature not wired back yet (see handoff)
fn color_argument(arguments: &[Argument]) -> Option<&Expression> {
    arguments
        .iter()
        .find(|argument| argument.name.as_deref() == Some("color"))
        .or_else(|| {
            arguments
                .iter()
                .filter(|argument| argument.name.is_none())
                .nth(2)
        })
        .map(|argument| &argument.value)
}

/// Collects the colour inputs `expression` can evaluate to into `leaves` (each once); false when
/// some leaf is something else (a computed colour, a function call), in which case nothing links.
#[allow(dead_code)] // L1: fork feature not wired back yet (see handoff)
fn collect(expression: &Expression, inputs: &HashSet<&str>, leaves: &mut Vec<String>) -> bool {
    match expression {
        Expression::Ternary {
            when_true,
            when_false,
            ..
        } => collect(when_true, inputs, leaves) && collect(when_false, inputs, leaves),
        Expression::Call {
            name, arguments, ..
        } if name == "color.new" => arguments
            .first()
            .is_some_and(|first| collect(&first.value, inputs, leaves)),
        Expression::Identifier(name, _) => {
            if inputs.contains(name.as_str()) {
                if !leaves.contains(name) {
                    leaves.push(name.clone());
                }
                true
            } else {
                name == "na" || is_named_constant(name)
            }
        }
        Expression::Literal(Literal::Color(_) | Literal::Na, _) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::compiler::{self, NoLibraries};
    use crate::pine::syntax::token::Limits;
    use crate::pine::tests::bench;

    fn links_of(body: &str) -> Vec<(String, StyleKind, usize)> {
        let source = format!("//@version=6\nindicator(\"t\")\n{body}");
        let program = compiler::compile(&source, Limits::default(), &NoLibraries);
        assert!(program.is_valid(), "{:?}", program.diagnostics);
        color_links(&program.statements, &program.input_schema)
            .into_iter()
            .map(|link| (link.input, link.kind, link.output_id))
            .collect()
    }

    const INPUTS: &str =
        "up = input.color(color.green, \"Up\")\ndn = input.color(color.red, \"Down\")\n";

    fn names(body: &str) -> Vec<String> {
        links_of(&format!("{INPUTS}{body}"))
            .into_iter()
            .map(|(input, _, _)| input)
            .collect()
    }

    #[test]
    fn a_named_color_argument_links() {
        assert_eq!(names("plot(close, color = up)"), ["up"]);
    }

    #[test]
    fn a_third_positional_argument_links() {
        assert_eq!(names("plot(close, \"t\", up)"), ["up"]);
    }

    #[test]
    fn a_ternary_with_na_links() {
        assert_eq!(names("plot(close, color = close > open ? up : na)"), ["up"]);
    }

    #[test]
    fn a_ternary_of_two_inputs_links_both() {
        assert_eq!(
            names("plot(close, color = close > open ? up : dn)"),
            ["up", "dn"]
        );
    }

    #[test]
    fn color_new_is_peeled() {
        assert_eq!(names("plot(close, color = color.new(up, 50))"), ["up"]);
    }

    #[test]
    fn nested_ternaries_link() {
        assert_eq!(
            names("plot(close, color = close > open ? (close > 1 ? up : na) : dn)"),
            ["up", "dn"]
        );
    }

    #[test]
    fn a_constant_next_to_the_input_is_neutral() {
        assert_eq!(
            names("plot(close, color = close > open ? up : color.red)"),
            ["up"]
        );
    }

    #[test]
    fn a_reassigned_input_does_not_link() {
        let body = format!("{INPUTS}up := color.blue\nplot(close, color = up)");
        assert!(links_of(&body).is_empty());
    }

    #[test]
    fn a_function_call_on_the_input_does_not_link() {
        assert!(names("plot(close, color = color.from_gradient(close, 0, 1, up, dn))").is_empty());
        assert!(names("f(c) => c\nplot(close, color = f(up))").is_empty());
    }

    #[test]
    fn an_hline_links() {
        let links = links_of(&format!("{INPUTS}hline(50, color = dn)"));
        assert_eq!(links.len(), 1);
        assert_eq!((links[0].0.as_str(), links[0].1), ("dn", StyleKind::Hline));
    }

    #[test]
    fn one_input_feeds_several_plots() {
        let links = links_of(&format!(
            "{INPUTS}plot(close, color = up)\nplot(open, color = up)"
        ));
        assert_eq!(links.len(), 2);
        assert_ne!(links[0].2, links[1].2);
    }

    #[test]
    fn ids_match_the_running_script() {
        let source = format!(
            "//@version=6\nindicator(\"t\")\n{INPUTS}plot(close, \"a\", up)\nhline(50, color = dn)\nplot(open, color = close > open ? up : dn)"
        );
        let program = compiler::compile(&source, Limits::default(), &NoLibraries);
        assert!(program.is_valid(), "{:?}", program.diagnostics);
        let links = color_links(&program.statements, &program.input_schema);
        assert_eq!(links.len(), 4);
        let bars = bench::bars(30, bench::MINUTE_MS);
        let session = bench::run_script(&source, &bars, false, |_| {});
        let rows = crate::pine::outputs::style_overrides::style_rows(&session.output());
        for link in &links {
            assert!(
                rows.iter()
                    .any(|row| row.kind == link.kind && row.output_id == link.output_id),
                "{link:?} in {rows:?}"
            );
        }
    }
}
