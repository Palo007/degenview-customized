//! The questions the model asks the user (Claude Code's AskUserQuestion tool), the user's reply,
//! and the draft a card keeps while the user picks. Pure: no I/O and no drawing.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The most questions one call asks, and the most options one question offers, as the tool does.
pub const MAX_QUESTIONS: usize = 4;
pub const MAX_OPTIONS: usize = 4;

/// One answer the model can be given for a question.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Question {
    pub question: String,
    /// A word or two for the chip over the question.
    #[serde(default)]
    pub header: String,
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    #[serde(default, rename = "multiSelect")]
    pub multi_select: bool,
}

/// The questions of one call (the tool's input), cut to [MAX_QUESTIONS] questions of at most
/// [MAX_OPTIONS] options each. Questions with no text and options with no label are dropped;
/// none when nothing is left to ask.
pub fn parse(input: &Value) -> Option<Vec<Question>> {
    let asked = input.get("questions")?.as_array()?;
    let questions: Vec<Question> = asked
        .iter()
        .filter_map(|value| serde_json::from_value::<Question>(value.clone()).ok())
        .filter(|question| !question.question.trim().is_empty())
        .take(MAX_QUESTIONS)
        .map(|mut question| {
            question
                .options
                .retain(|option| !option.label.trim().is_empty());
            question.options.truncate(MAX_OPTIONS);
            question
        })
        .collect();
    (!questions.is_empty()).then_some(questions)
}

/// What one question was answered with.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Answer {
    pub question: String,
    /// The chosen labels (and the user's own words) joined by ", ".
    pub value: String,
}

/// How the user met a call's questions.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Reply {
    Answered(Vec<Answer>),
    /// Stop, or the run ended first: the model carries on without an answer.
    Skipped,
}

/// A question's draft: the options picked and, when the user chose "Other", their own words.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct Row {
    picked: Vec<usize>,
    other: Option<String>,
}

impl Row {
    fn is_complete(&self) -> bool {
        match &self.other {
            Some(text) => !text.trim().is_empty(),
            None => !self.picked.is_empty(),
        }
    }
}

/// What the user has picked so far in a card, one row per question.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Draft {
    rows: Vec<Row>,
}

impl Draft {
    pub fn new(questions: &[Question]) -> Self {
        Self {
            rows: vec![Row::default(); questions.len()],
        }
    }

    /// Whether the draft is for exactly these questions.
    pub fn fits(&self, questions: &[Question]) -> bool {
        self.rows.len() == questions.len()
    }

    pub fn is_picked(&self, question: usize, option: usize) -> bool {
        self.rows
            .get(question)
            .is_some_and(|row| row.picked.contains(&option))
    }

    /// Whether "Other" is open for question `question`.
    pub fn other_open(&self, question: usize) -> bool {
        self.rows
            .get(question)
            .is_some_and(|row| row.other.is_some())
    }

    /// Picks `option` of question `at`: a single choice replaces the pick and the "Other" text, a
    /// multiple choice toggles it.
    pub fn pick(&mut self, at: usize, question: &Question, option: usize) {
        let Some(row) = self.rows.get_mut(at) else {
            return;
        };
        if option >= question.options.len() {
            return;
        }
        if question.multi_select {
            match row.picked.iter().position(|picked| *picked == option) {
                Some(index) => {
                    row.picked.remove(index);
                }
                None => {
                    row.picked.push(option);
                    row.picked.sort_unstable();
                }
            }
        } else {
            row.picked = vec![option];
            row.other = None;
        }
    }

    /// Opens or closes "Other": a single choice drops the picked option for it.
    pub fn toggle_other(&mut self, at: usize, question: &Question) {
        let Some(row) = self.rows.get_mut(at) else {
            return;
        };
        if row.other.take().is_some() {
            return;
        }
        if !question.multi_select {
            row.picked.clear();
        }
        row.other = Some(String::new());
    }

    /// The user's own words, while "Other" is open.
    pub fn other_mut(&mut self, at: usize) -> Option<&mut String> {
        self.rows.get_mut(at)?.other.as_mut()
    }

    /// Every question has an answer, and an open "Other" has words in it.
    pub fn is_complete(&self) -> bool {
        !self.rows.is_empty() && self.rows.iter().all(Row::is_complete)
    }

    /// Whether a click on an option answers at once: one question, one choice.
    pub fn answers_on_click(questions: &[Question]) -> bool {
        matches!(questions, [only] if !only.multi_select)
    }

    /// The reply for the draft, once it is complete.
    pub fn reply(&self, questions: &[Question]) -> Option<Reply> {
        if !self.is_complete() || self.rows.len() != questions.len() {
            return None;
        }
        let answers = questions
            .iter()
            .zip(&self.rows)
            .map(|(question, row)| {
                let mut values: Vec<&str> = row
                    .picked
                    .iter()
                    .filter_map(|index| question.options.get(*index))
                    .map(|option| option.label.as_str())
                    .collect();
                if let Some(text) = &row.other {
                    values.push(text.trim());
                }
                Answer {
                    question: question.question.clone(),
                    value: values.join(", "),
                }
            })
            .collect();
        Some(Reply::Answered(answers))
    }
}
