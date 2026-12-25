//! How a card's topics are scored from the topic model's vectors: the card
//! is compared with each topic (its name and description) and with the
//! nearest cards the user has tagged, which stand as further examples of
//! their topics; one softmax over all of them gives a probability a topic.
//! The most probable topic is assigned when it is probable enough;
//! otherwise the best few are suggested.

use crate::topic_model::similarity;
use regex::Regex;
use std::sync::LazyLock;

/// A topic a card may get, with its vector, and whether it has a
/// description (a bare name is only ever suggested: see [`decide`]).
#[derive(Debug, Clone)]
pub struct TopicVector {
    pub name: String,
    pub vector: Vec<f32>,
    pub described: bool,
}

/// A card the user has tagged (or accepted topics for), with its vector.
#[derive(Debug, Clone)]
pub struct TaggedCard {
    pub vector: Vec<f32>,
    pub topics: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScoringParams {
    /// Temperature of the softmax over the card's similarities: lower makes
    /// the most similar topic more probable. Depends on the model.
    pub temperature: f32,
    /// Tagged cards consulted, nearest first.
    pub neighbours: usize,
    /// Taken from a tagged card's similarity before it is weighed against
    /// the topics' own: cards of a subject resemble each other more than they
    /// resemble a topic's description. Depends on the model.
    pub neighbour_offset: f32,
    /// Added to a topic's similarity when the card names it.
    pub name_bonus: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScoredTopic {
    pub name: String,
    pub probability: f32,
    pub described: bool,
}

/// The topics' probabilities for a card, most probable first. `words` is
/// the card's text as [`card_text`] gives it (for the name bonus).
pub fn score_topics(card: &[f32], words: &str, topics: &[TopicVector], tagged: &[TaggedCard], params: &ScoringParams) -> Vec<ScoredTopic> {
    if topics.is_empty() {
        return Vec::new();
    }
    let words = format!(" {} ", word_key(words));
    let logits: Vec<f32> = topics
        .iter()
        .map(|t| {
            let named = params.name_bonus != 0.0 && names_topic(&words, &t.name);
            (similarity(card, &t.vector) + if named { params.name_bonus } else { 0.0 }) / params.temperature
        })
        .collect();
    // The nearest tagged cards, each an example of its topics (a card with
    // several splits its weight among them).
    let mut nearest: Vec<(f32, Vec<usize>)> = Vec::new();
    if params.neighbours > 0 {
        nearest = tagged
            .iter()
            .map(|c| (similarity(card, &c.vector), topics.iter().enumerate().filter(|(_, t)| c.topics.contains(&t.name)).map(|(i, _)| i).collect::<Vec<_>>()))
            .filter(|(_, own)| !own.is_empty())
            .collect();
        nearest.sort_by(|a, b| b.0.total_cmp(&a.0));
        nearest.truncate(params.neighbours);
    }
    let example_logits: Vec<f32> = nearest.iter().map(|(s, _)| (s - params.neighbour_offset) / params.temperature).collect();
    let max = logits.iter().chain(&example_logits).copied().fold(f32::NEG_INFINITY, f32::max);
    let mut mass: Vec<f32> = logits.iter().map(|l| (l - max).exp()).collect();
    let mut total: f32 = mass.iter().sum();
    for ((_, own), l) in nearest.iter().zip(&example_logits) {
        let e = (l - max).exp();
        total += e;
        for &i in own {
            mass[i] += e / own.len() as f32;
        }
    }
    let probability: Vec<f32> = mass.into_iter().map(|m| m / total).collect();

    let mut scored: Vec<ScoredTopic> = topics.iter().zip(probability).map(|(t, p)| ScoredTopic { name: t.name.clone(), probability: p, described: t.described }).collect();
    scored.sort_by(|a, b| b.probability.total_cmp(&a.probability));
    scored
}

/// What a card gets: the topic assigned when the most probable one reaches
/// the threshold, and otherwise the best few as suggestions.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Decision {
    pub assigned: Vec<String>,
    pub suggested: Vec<String>,
}

pub const SUGGESTIONS: usize = 3;

/// The fewest topics a card is scored among for the model to assign one:
/// over a short list the probabilities run high whatever the card (a
/// subject of one topic gives it all), and the threshold was measured on
/// lists of 6 topics and more (examples/topic_eval.rs).
pub const MIN_TOPICS_TO_ASSIGN: usize = 6;

/// What a card gets from its topics as scored (`candidates` of them, the
/// most probable first, less any the card has or its user dismissed): the
/// most probable assigned when it reaches `threshold`, has a description and
/// was scored among enough topics; otherwise the best few suggested. A bare
/// topic name is only ever suggested: on bare names the model is right too
/// seldom to tag a card by itself. No threshold: suggestions only.
pub fn decide(scored: &[ScoredTopic], candidates: usize, threshold: Option<f32>) -> Decision {
    match (scored.first(), threshold) {
        (Some(best), Some(threshold)) if best.probability >= threshold && best.described && candidates >= MIN_TOPICS_TO_ASSIGN => {
            Decision { assigned: vec![best.name.clone()], suggested: Vec::new() }
        }
        (Some(_), _) => Decision { assigned: Vec::new(), suggested: scored.iter().take(SUGGESTIONS).map(|s| s.name.clone()).collect() },
        (None, _) => Decision::default(),
    }
}

/// Lower-case words separated by single spaces, for matching names.
fn word_key(text: &str) -> String {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Whether the card's words (as `" {word_key} "`) contain the topic's name
/// as whole words. Short or generic names (one word under five letters)
/// are not matched.
fn names_topic(words: &str, name: &str) -> bool {
    let key = word_key(name);
    if key.is_empty() || (!key.contains(' ') && key.chars().count() < 5) {
        return false;
    }
    words.contains(&format!(" {key} "))
}

/// The text a topic is compared as: its name, and its description if it
/// has one.
pub fn topic_text(name: &str, description: Option<&str>) -> String {
    match description.map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => format!("{}: {d}", name.trim()),
        None => name.trim().to_string(),
    }
}

static IMAGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!\[[^\]]*\]\([^)]*\)").unwrap());
static FALLBACK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\*\*\[Question \d+ - Needs Review\]\*\*|\*\(Extraction incomplete[^)]*\)\*?:?").unwrap());
static EMPHASIS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\*{1,3}([^\s*](?:[^*\n]*[^\s*])?)\*{1,3}").unwrap());
static MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\[\s*\d+\s*marks?\s*\]|\(\s*\d+\s*marks?\s*\)").unwrap());
static OPTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[MCQ:[A-Z]\]").unwrap());
static LIST_MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s*[-+]\s+").unwrap());
static TEXT_COMMAND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\(?:text|mathrm|textbf|mathbf|mathit|textit|operatorname|boldsymbol|mathbb|vec|overline|underline|hat|bar|dot|ddot)\s*\{([^{}]*)\}").unwrap());
static ENVIRONMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\(?:begin|end)\{([a-zA-Z*]+)\}").unwrap());
static COMMAND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\([a-zA-Z]+)").unwrap());

/// LaTeX commands read as the words they stand for.
const COMMAND_WORDS: &[(&str, &str)] = &[
    ("int", "integral"), ("iint", "integral"), ("oint", "integral"), ("sum", "sum"), ("prod", "product"), ("lim", "limit"),
    ("frac", "fraction"), ("dfrac", "fraction"), ("tfrac", "fraction"), ("sqrt", "square root"), ("log", "log"), ("ln", "ln"), ("exp", "exp"),
    ("sin", "sin"), ("cos", "cos"), ("tan", "tan"), ("sec", "sec"), ("csc", "cosec"), ("cosec", "cosec"), ("cot", "cot"),
    ("arcsin", "arcsin"), ("arccos", "arccos"), ("arctan", "arctan"), ("sinh", "sinh"), ("cosh", "cosh"), ("tanh", "tanh"),
    ("infty", "infinity"), ("pi", "pi"), ("theta", "theta"), ("alpha", "alpha"), ("beta", "beta"), ("gamma", "gamma"), ("delta", "delta"),
    ("Delta", "delta"), ("lambda", "lambda"), ("mu", "mu"), ("sigma", "sigma"), ("Sigma", "sigma"), ("omega", "omega"), ("Omega", "ohm"),
    ("rho", "rho"), ("phi", "phi"), ("epsilon", "epsilon"), ("varepsilon", "epsilon"), ("tau", "tau"),
    ("times", "times"), ("div", "divided by"), ("leq", "less than or equal to"), ("le", "less than or equal to"),
    ("geq", "greater than or equal to"), ("ge", "greater than or equal to"), ("neq", "not equal to"), ("approx", "approximately"),
    ("rightarrow", "to"), ("xrightarrow", "to"), ("to", "to"), ("rightleftharpoons", "equilibrium"), ("pm", "plus or minus"), ("degree", "degrees"), ("circ", "degrees"),
    ("binom", "binomial"), ("mid", "given"), ("cup", "union"), ("cap", "intersection"), ("in", "in"), ("partial", "partial"), ("nabla", "gradient"),
];

const ENVIRONMENT_WORDS: &[(&str, &str)] = &[("pmatrix", "matrix"), ("bmatrix", "matrix"), ("vmatrix", "determinant"), ("matrix", "matrix"), ("cases", "cases"), ("array", "")];

/// A card's text as the topic model reads it: the words of the question,
/// without image links, marks, option markers, fallback notes, Markdown and
/// LaTeX markup (a LaTeX command becomes the word it stands for).
pub fn card_text(content: &str) -> String {
    let text = IMAGE.replace_all(content, " ");
    let text = FALLBACK.replace_all(&text, " ");
    let text = MARKS.replace_all(&text, " ");
    let text = EMPHASIS.replace_all(&text, "$1");
    let text = OPTION.replace_all(&text, " ");
    let text = LIST_MARK.replace_all(&text, " ");
    let text = TEXT_COMMAND.replace_all(&text, " $1 ");
    let text = ENVIRONMENT.replace_all(&text, |c: &regex::Captures| {
        let name = c[1].trim_end_matches('*');
        format!(" {} ", ENVIRONMENT_WORDS.iter().find(|(e, _)| *e == name).map_or("", |(_, w)| *w))
    });
    let text = COMMAND.replace_all(&text, |c: &regex::Captures| {
        format!(" {} ", COMMAND_WORDS.iter().find(|(cmd, _)| *cmd == &c[1]).map_or("", |(_, w)| *w))
    });
    let text: String = text
        .chars()
        .map(|c| if matches!(c, '$' | '{' | '}' | '\\' | '*' | '#' | '|' | '`' | '_' | '^' | '~' | '&') { ' ' } else { c })
        .collect();
    let text = text.replace("---", " ");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cards_markup_is_read_as_words() {
        let card = "**[Question 3 - Needs Review]**\n\nFind $\\int_0^{1} \\frac{x}{\\sqrt{1+x^2}} \\, dx$ for $\\theta \\leq \\pi$.\n\n**[4 marks]**\n- [MCQ:A] $\\text{yes}$\n\n![Diagram](output/x/diagrams/a.png)\n| a | b |\n| --- | --- |";
        assert_eq!(card_text(card), "Find integral 0 1 fraction x square root 1+x 2 , dx for theta less than or equal to pi . yes a b");
    }

    #[test]
    fn a_topic_is_compared_by_name_and_description() {
        assert_eq!(topic_text(" Integration ", Some("Areas under curves.")), "Integration: Areas under curves.");
        assert_eq!(topic_text("Integration", Some("  ")), "Integration");
        assert_eq!(topic_text("Integration", None), "Integration");
    }

    fn topic(name: &str, vector: [f32; 2]) -> TopicVector {
        TopicVector { name: name.into(), vector: vector.to_vec(), described: true }
    }

    const PARAMS: ScoringParams = ScoringParams { temperature: 0.1, neighbours: 3, neighbour_offset: 0.0, name_bonus: 0.0 };

    #[test]
    fn the_closest_topic_is_the_most_probable() {
        let topics = [topic("Waves", [1.0, 0.0]), topic("Forces", [0.0, 1.0])];
        let scored = score_topics(&[0.8, 0.6], "", &topics, &[], &PARAMS);
        assert_eq!(scored[0].name, "Waves");
        assert!((scored.iter().map(|s| s.probability).sum::<f32>() - 1.0).abs() < 1e-5);
        assert!(scored[0].probability > 0.8);
        // Whether a topic has a description goes with its score.
        assert!(scored[0].described);
        let bare = TopicVector { name: "Bare".into(), vector: vec![1.0, 0.0], described: false };
        assert!(!score_topics(&[1.0, 0.0], "", &[bare], &[], &PARAMS)[0].described);
    }

    #[test]
    fn tagged_cards_pull_a_card_towards_their_topics() {
        let topics = [topic("Waves", [1.0, 0.0]), topic("Forces", [0.0, 1.0])];
        let card = [0.75f32.sqrt(), 0.5]; // nearer Waves
        let alone = score_topics(&card, "", &topics, &[], &PARAMS);
        assert_eq!(alone[0].name, "Waves");
        let tagged = [TaggedCard { vector: card.to_vec(), topics: vec!["Forces".into()] }];
        let helped = score_topics(&card, "", &topics, &tagged, &PARAMS);
        assert_eq!(helped[0].name, "Forces");
        // A tagged card's topics outside the list are not counted.
        let elsewhere = [TaggedCard { vector: card.to_vec(), topics: vec!["Other".into()] }];
        assert_eq!(score_topics(&card, "", &topics, &elsewhere, &PARAMS), alone);
    }

    /// A tagged card unlike the new one hardly changes its topics: one
    /// tagged card must not cap every other card's confidence.
    #[test]
    fn a_dissimilar_tagged_card_barely_moves_a_card() {
        let topics = [topic("Waves", [1.0, 0.0]), topic("Forces", [0.0, 1.0])];
        let card = [1.0f32, 0.0];
        let alone = score_topics(&card, "", &topics, &[], &PARAMS);
        let far = [TaggedCard { vector: vec![0.0, 1.0], topics: vec!["Forces".into()] }];
        let with = score_topics(&card, "", &topics, &far, &PARAMS);
        assert_eq!(with[0].name, "Waves");
        assert!(alone[0].probability - with[0].probability < 0.01, "{alone:?} {with:?}");
    }

    #[test]
    fn a_card_that_names_a_topic_leans_to_it() {
        let topics = [topic("Lord of the Flies", [1.0, 0.0]), topic("Macbeth", [0.0, 1.0])];
        let params = ScoringParams { name_bonus: 0.3, ..PARAMS };
        let card = [0.8f32, 0.6];
        assert_eq!(score_topics(&card, "How does Shakespeare present Macbeth?", &topics, &[], &params)[0].name, "Macbeth");
        // A name is matched as whole words, and short one-word names not at all.
        assert_eq!(score_topics(&card, "Macbethian", &topics, &[], &params)[0].name, "Lord of the Flies");
        assert!(!names_topic(" the dna of a cell ", "DNA"));
    }

    #[test]
    fn a_confident_topic_is_assigned_and_otherwise_three_are_suggested() {
        let scored = |p: [f32; 4]| -> Vec<ScoredTopic> { ["A", "B", "C", "D"].iter().zip(p).map(|(n, p)| ScoredTopic { name: n.to_string(), probability: p, described: true }).collect() };
        let enough = MIN_TOPICS_TO_ASSIGN;
        assert_eq!(decide(&scored([0.7, 0.2, 0.05, 0.05]), enough, Some(0.6)), Decision { assigned: vec!["A".into()], suggested: vec![] });
        assert_eq!(decide(&scored([0.5, 0.3, 0.1, 0.1]), enough, Some(0.6)), Decision { assigned: vec![], suggested: vec!["A".into(), "B".into(), "C".into()] });
        // No threshold (automatic tagging off, or a card with topics): suggestions only.
        assert_eq!(decide(&scored([0.7, 0.2, 0.05, 0.05]), enough, None), Decision { assigned: vec![], suggested: vec!["A".into(), "B".into(), "C".into()] });
        assert_eq!(decide(&[], enough, Some(0.6)), Decision::default());
    }

    /// The model is right too seldom on a bare topic name, or among a few
    /// topics, to tag a card by itself: those are only suggested.
    #[test]
    fn a_bare_name_or_a_short_list_is_only_suggested() {
        let bare = [ScoredTopic { name: "A".into(), probability: 0.99, described: false }, ScoredTopic { name: "B".into(), probability: 0.01, described: true }];
        assert_eq!(decide(&bare, MIN_TOPICS_TO_ASSIGN, Some(0.6)), Decision { assigned: vec![], suggested: vec!["A".into(), "B".into()] });
        let described = [ScoredTopic { name: "A".into(), probability: 0.99, described: true }];
        assert_eq!(decide(&described, MIN_TOPICS_TO_ASSIGN - 1, Some(0.6)), Decision { assigned: vec![], suggested: vec!["A".into()] });
        assert_eq!(decide(&described, MIN_TOPICS_TO_ASSIGN, Some(0.6)), Decision { assigned: vec!["A".into()], suggested: vec![] });
    }
}
