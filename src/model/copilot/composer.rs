//! What the composer offers: the "/" commands of its pop-up, and the model and effort a chat is
//! asked with. Pure.

/// One "/" command, as the pop-up lists it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SlashCommand {
    /// With the slash.
    pub name: &'static str,
    /// One line, shown gray beside the name.
    pub description: &'static str,
    /// Takes arguments, so Enter on its bare name completes it instead of running it.
    pub takes_arguments: bool,
}

/// `/compact`: summarise the older messages of a chat.
pub const COMPACT_COMMAND: SlashCommand = SlashCommand {
    name: "/compact",
    description: "Summarise older messages to save context",
    takes_arguments: false,
};

/// `/new`: start a new chat.
pub const NEW_COMMAND: SlashCommand = SlashCommand {
    name: "/new",
    description: "Start a new chat",
    takes_arguments: false,
};

/// Every command, in the order the pop-up lists them.
pub const SLASH_COMMANDS: [SlashCommand; 10] = [
    COMPACT_COMMAND,
    NEW_COMMAND,
    SlashCommand {
        name: "/dispatch",
        description: "Cheap helpers gather facts in parallel, then the model answers",
        takes_arguments: true,
    },
    SlashCommand {
        name: "/best-of-n",
        description: "n independent researchers answer, one summariser merges",
        takes_arguments: true,
    },
    SlashCommand {
        name: "/multi-turn-debate",
        description: "Two agents argue for and against, a fresh judge summarises",
        takes_arguments: true,
    },
    SlashCommand {
        name: "/multi-angle-research",
        description: "Macro, sector and company research in parallel, then a synthesis",
        takes_arguments: true,
    },
    SlashCommand {
        name: "/thesis-killer",
        description: "Attack up to five critical assumptions of a thesis",
        takes_arguments: true,
    },
    SlashCommand {
        name: "/hypothesis-race",
        description: "Compare competing explanations and check the deciding question",
        takes_arguments: true,
    },
    SlashCommand {
        name: "/find-laggers",
        description: "Find beneficiaries of a catalyst that have not moved yet",
        takes_arguments: true,
    },
    SlashCommand {
        name: "/elliott",
        description: "Expert Elliott wave analysis on three timeframes, drawn as scenarios",
        takes_arguments: true,
    },
];

/// The commands the pop-up offers for what is in the box: only while the text is a "/" and a
/// first word still being typed (no space yet), those whose name starts with it, ignoring case.
pub fn slash_matches(commands: &[SlashCommand], text: &str) -> Vec<SlashCommand> {
    if !text.starts_with('/') || text.chars().any(char::is_whitespace) {
        return Vec::new();
    }
    let typed = text.to_ascii_lowercase();
    commands
        .iter()
        .filter(|command| command.name.starts_with(&typed))
        .copied()
        .collect()
}

/// Whether Enter should run `text` as it stands: it is exactly one command's name.
pub fn is_exact_command(commands: &[SlashCommand], text: &str) -> bool {
    commands
        .iter()
        .any(|command| !command.takes_arguments && command.name.eq_ignore_ascii_case(text))
}

/// The box's text after a command is completed: its name and a space.
pub fn completion(command: &SlashCommand) -> String {
    format!("{} ", command.name)
}

/// How hard the model thinks, as the CLI's `--effort` names it. "Default" is no value at all.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effort {
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

impl Effort {
    pub const ALL: [Effort; 5] = [
        Effort::Low,
        Effort::Medium,
        Effort::High,
        Effort::XHigh,
        Effort::Max,
    ];

    /// What `--effort` is given.
    pub fn value(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::XHigh => "xhigh",
            Self::Max => "max",
        }
    }

    /// What the menu shows.
    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::XHigh => "Extra high",
            Self::Max => "Max",
        }
    }

    /// The effort a saved value names; none for anything this version does not know.
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|effort| effort.value() == value)
    }
}

/// A model the composer's menu offers: the CLI's name for it and what the person reads.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModelOption {
    pub value: String,
    pub name: String,
}

impl ModelOption {
    pub fn new(value: &str, name: &str) -> Self {
        Self {
            value: value.to_owned(),
            name: name.to_owned(),
        }
    }
}

/// The three aliases every install has, listed first in the menu.
pub fn main_models() -> Vec<ModelOption> {
    vec![
        ModelOption::new("opus", "Opus"),
        ModelOption::new("sonnet", "Sonnet"),
        ModelOption::new("haiku", "Haiku"),
    ]
}

/// The short name of `value`: the CLI's own name when `known` lists it, else the alias' plain
/// name, else the value as saved.
pub fn model_label(value: &str, known: &[ModelOption]) -> String {
    known
        .iter()
        .find(|model| model.value == value)
        .map(|model| model.name.clone())
        .or_else(|| {
            main_models()
                .into_iter()
                .find(|model| model.value == value)
                .map(|model| model.name)
        })
        .unwrap_or_else(|| value.to_owned())
}

/// What a chat is asked with, when the person chose: none means the default of Settings (model)
/// or no flag at all (effort).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Pick {
    pub model: Option<String>,
    pub effort: Option<Effort>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str) -> Vec<&'static str> {
        slash_matches(&SLASH_COMMANDS, text)
            .iter()
            .map(|c| c.name)
            .collect()
    }

    #[test]
    fn a_lone_slash_lists_every_command_and_a_prefix_narrows_them() {
        assert_eq!(names("/").len(), 10);
        assert_eq!(names("/e"), ["/elliott"]);
        assert_eq!(names("/b"), ["/best-of-n"]);
        assert_eq!(names("/c"), ["/compact"]);
        assert_eq!(names("/N"), ["/new"]);
        assert_eq!(names("/compact"), ["/compact"]);
        assert!(names("/zzz").is_empty());
    }

    #[test]
    fn the_pop_up_is_only_for_a_first_word_still_being_typed() {
        assert!(names("").is_empty());
        assert!(names("compact").is_empty());
        assert!(names("hello /c").is_empty());
        assert!(names("/compact now").is_empty());
        assert!(names("/compact ").is_empty());
        assert!(names("/c\nx").is_empty());
    }

    #[test]
    fn enter_runs_only_an_exact_command_and_completion_adds_a_space() {
        let all = &SLASH_COMMANDS;
        assert!(is_exact_command(all, "/new"));
        assert!(is_exact_command(all, "/COMPACT"));
        assert!(!is_exact_command(all, "/ne"));
        assert!(!is_exact_command(all, "/"));
        assert!(!is_exact_command(all, "/best-of-n"));
        assert_eq!(completion(&SLASH_COMMANDS[1]), "/new ");
    }

    #[test]
    fn a_shorter_list_offers_only_its_commands() {
        let names: Vec<_> = slash_matches(&[NEW_COMMAND], "/")
            .iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(names, ["/new"]);
        assert!(!is_exact_command(&[NEW_COMMAND], "/compact"));
    }

    #[test]
    fn efforts_round_trip_through_their_cli_values() {
        let values: Vec<_> = Effort::ALL.iter().map(|e| e.value()).collect();
        assert_eq!(values, ["low", "medium", "high", "xhigh", "max"]);
        for effort in Effort::ALL {
            assert_eq!(Effort::parse(effort.value()), Some(effort));
        }
        assert_eq!(Effort::parse("turbo"), None);
        assert_eq!(Effort::parse(""), None);
        assert_eq!(Effort::XHigh.label(), "Extra high");
    }

    #[test]
    fn a_model_is_named_by_the_loaded_list_then_the_alias_then_as_saved() {
        let known = [ModelOption::new("sonnet", "Sonnet 5.5")];
        assert_eq!(model_label("sonnet", &known), "Sonnet 5.5");
        assert_eq!(model_label("opus", &known), "Opus");
        assert_eq!(model_label("haiku", &[]), "Haiku");
        assert_eq!(model_label("claude-x-1", &known), "claude-x-1");
        let values: Vec<_> = main_models().into_iter().map(|m| m.value).collect();
        assert_eq!(values, ["opus", "sonnet", "haiku"]);
    }
}
