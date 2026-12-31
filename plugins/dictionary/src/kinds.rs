//! What the parts of the plug-in hand each other.

/// A word as it is shown: from the words that come with the plug-in, or from Youdao.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// The headword, as a dictionary writes it.
    pub word: String,
    /// What was asked for, where that is a form of `word`: `went`.
    pub form: Option<String>,
    /// In IPA without the strokes around it. Empty where it is not known.
    pub uk: String,
    pub us: String,
    pub senses: Vec<Sense>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sense {
    /// `n.`, `adj.`; empty where there is none.
    pub part: String,
    pub text: String,
}

/// What Youdao has on a word or a Chinese expression.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// The word itself, where it is English and known.
    pub entry: Option<Entry>,
    /// English for a Chinese expression, the best first, each once.
    pub english: Vec<Word>,
    pub examples: Vec<Example>,
}

/// An English word for a Chinese expression.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Word {
    pub word: String,
    /// What it means, in one line; empty until it is known.
    pub meaning: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Example {
    pub english: String,
    pub chinese: String,
}

/// What a text is, before anything is looked up on the net.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Nothing,
    /// One English word or a phrase that is among the plug-in's words.
    Known(Entry),
    /// The words of a name in code that are worth looking up, one to three: `isIdempotent`, `user_quota_exceeded`.
    Parts(Vec<Entry>),
    /// One English word that is not among them, or a phrase of two or three. It is not to be sent without a look at
    /// `terms::at_once`: a phrase may be a sentence.
    Unknown(String),
    /// Chinese to find English for.
    Chinese(String),
    /// A sentence, or anything else a dictionary has nothing to say on.
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Accent {
    Uk,
    #[default]
    Us,
}
