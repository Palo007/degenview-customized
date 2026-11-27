//! How a script's inputs are laid out in a settings form: sections by `group`, lines by
//! `inline`, and the one tooltip a line shows.

use crate::pine::compiler::program::{InputDefinition, InputSchema};

#[cfg(test)]
mod tests;

/// Inputs under one group title (None: the ungrouped ones).
pub struct Section<'a> {
    pub title: Option<&'a str>,
    pub lines: Vec<Line<'a>>,
}

/// Inputs on one row. An input without `inline` is a line of its own.
pub struct Line<'a> {
    pub inputs: Vec<&'a InputDefinition>,
    /// The tooltip of the last member that has one.
    pub tooltip: Option<&'a str>,
}

/// Sections in the order each group first appears. An `inline` id joins inputs only inside one
/// section, and the line sits where its first member is.
pub fn sections(schema: &InputSchema) -> Vec<Section<'_>> {
    let mut sections: Vec<Section<'_>> = Vec::new();
    for input in &schema.inputs {
        let title = input.group.as_deref();
        let at = match sections.iter().position(|s| s.title == title) {
            Some(at) => at,
            None => {
                sections.push(Section {
                    title,
                    lines: Vec::new(),
                });
                sections.len() - 1
            }
        };
        let section = &mut sections[at];
        let joined = input.inline.as_ref().and_then(|id| {
            section
                .lines
                .iter_mut()
                .find(|line| line.inputs.iter().any(|i| i.inline.as_ref() == Some(id)))
        });
        match joined {
            Some(line) => line.inputs.push(input),
            None => section.lines.push(Line {
                inputs: vec![input],
                tooltip: None,
            }),
        }
    }
    for line in sections.iter_mut().flat_map(|s| s.lines.iter_mut()) {
        line.tooltip = line
            .inputs
            .iter()
            .rev()
            .find_map(|input| input.tooltip.as_deref());
    }
    sections
}
