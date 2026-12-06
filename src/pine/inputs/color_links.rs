//! Which plots an `input.color` colours: the plots whose `color` argument is that input (or a
//! ternary of it, or `color.new` of it). The Inputs tab shows the stroke controls of those plots
//! next to the colour. Pure: it reads the program's statements and input schema.

use crate::pine::compiler::is_named_constant;
use crate::pine::compiler::program::{InputSchema, InputValue};
use crate::pine::outputs::LineStyle;
use crate::pine::outputs::style_overrides::{StyleKind, StyleRow};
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

/// Stand-in style rows for the calls `links` point at, read off the source: what a linked colour
/// input needs (title and line width) to show its stroke controls before, or without, a run that
/// says what the script draws (a hidden script never runs).
pub fn static_rows(statements: &[Statement], links: &[ColorLink]) -> Vec<StyleRow> {
    let mut rows: Vec<StyleRow> = Vec::new();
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
        let (kind, fallback, line_style) = match name.as_str() {
            "plot" => (StyleKind::Plot, "Plot", LineStyle::Solid),
            "hline" => (StyleKind::Hline, "Hline", LineStyle::Dashed),
            _ => continue,
        };
        if !links
            .iter()
            .any(|link| link.kind == kind && link.output_id == *site)
            || rows
                .iter()
                .any(|row| row.kind == kind && row.output_id == *site)
        {
            continue;
        }
        let plot = kind == StyleKind::Plot;
        rows.push(StyleRow {
            kind,
            output_id: *site,
            title: title_argument(arguments).unwrap_or_else(|| fallback.to_owned()),
            default_color: None,
            default_width: Some(width_argument(arguments).unwrap_or(1)),
            default_kind: None,
            default_line_style: Some(line_style),
            default_price_line: plot.then_some(false),
            default_join: plot.then_some(false),
        });
    }
    rows
}

/// The `title` argument when it is a string literal: the one named so, else the second positional.
fn title_argument(arguments: &[Argument]) -> Option<String> {
    let argument = arguments
        .iter()
        .find(|argument| argument.name.as_deref() == Some("title"))
        .or_else(|| {
            arguments
                .iter()
                .filter(|argument| argument.name.is_none())
                .nth(1)
        })?;
    match &argument.value {
        Expression::Literal(Literal::String(title), _) => Some(title.clone()),
        _ => None,
    }
}

/// The `linewidth` argument when it is a whole-number literal.
fn width_argument(arguments: &[Argument]) -> Option<usize> {
    let argument = arguments
        .iter()
        .find(|argument| argument.name.as_deref() == Some("linewidth"))?;
    match &argument.value {
        Expression::Literal(Literal::Int(width), _) => usize::try_from(*width).ok(),
        _ => None,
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

    #[test]
    fn a_script_that_has_not_run_still_has_rows_for_its_linked_plots() {
        let source = format!(
            "//@version=6\nindicator(\"t\")\n{INPUTS}plot(close, 'MA 1', up, linewidth = 3)\nplot(open, color = dn)\nhline(50, \"Mid\", color = up)\nplot(high, \"free\", color.blue)"
        );
        let program = compiler::compile(&source, Limits::default(), &NoLibraries);
        assert!(program.is_valid(), "{:?}", program.diagnostics);
        let links = color_links(&program.statements, &program.input_schema);
        let rows = static_rows(&program.statements, &links);
        let seen: Vec<_> = rows
            .iter()
            .map(|row| (row.kind, row.title.as_str(), row.default_width))
            .collect();
        assert_eq!(
            seen,
            [
                (StyleKind::Plot, "MA 1", Some(3)),
                (StyleKind::Plot, "Plot", Some(1)),
                (StyleKind::Hline, "Mid", Some(1)),
            ]
        );
        let bars = bench::bars(30, bench::MINUTE_MS);
        let session = bench::run_script(&source, &bars, false, |_| {});
        let ran = crate::pine::outputs::style_overrides::style_rows(&session.output());
        for row in &rows {
            assert!(
                ran.iter()
                    .any(|r| r.kind == row.kind && r.output_id == row.output_id)
            );
        }
    }
}
