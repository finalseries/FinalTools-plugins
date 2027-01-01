//! What the parts of the plug-in hand each other.

/// What FinalTools is in, and so what is said here. To one who has it in Chinese a Chinese word is what others are looked up for;
/// to anybody else it is one to be explained.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    Chinese,
    English,
}

impl Lang {
    /// As FinalTools names it. One from before it said so has most of its people in China.
    pub fn of(tag: &str) -> Lang {
        if tag.is_empty() || tag.starts_with("zh") {
            Lang::Chinese
        } else {
            Lang::English
        }
    }

    pub fn say<T>(self, chinese: T, english: T) -> T {
        match self {
            Lang::Chinese => chinese,
            Lang::English => english,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tongue {
    #[default]
    English,
    Japanese,
    /// A word that is explained, in an interface that is not in Chinese.
    Chinese,
}

/// A word or an expression, and the language it is looked up in. Chinese is looked up in the one its words are wanted in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Term {
    pub text: String,
    pub tongue: Tongue,
}

impl Term {
    pub fn new(text: &str, tongue: Tongue) -> Term {
        Term {
            text: text.into(),
            tongue,
        }
    }
}

/// A word as it is shown: from the words that come with the plug-in, or from Youdao.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// The headword, as a dictionary writes it.
    pub word: String,
    pub tongue: Tongue,
    /// What was asked for, where that is a form of `word`: `went`.
    pub form: Option<String>,
    /// In IPA without the strokes around it. Empty where it is not known.
    pub uk: String,
    pub us: String,
    /// How a Japanese word is read, and the mora its voice goes down after: `ねこ` and `1`. Empty where it is not known.
    pub kana: String,
    pub tone: String,
    /// How a Chinese word is read: `ài`.
    pub pinyin: String,
    /// The same Chinese word in the other characters: `Traditional 愛`. Empty where there is no other.
    pub also: String,
    pub senses: Vec<Sense>,
}

impl Entry {
    pub fn term(&self) -> Term {
        Term::new(&self.word, self.tongue)
    }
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
    /// The word itself, where it is not Chinese and known.
    pub entry: Option<Entry>,
    /// English or Japanese for a Chinese expression, the best first, each once.
    pub words: Vec<Word>,
    pub examples: Vec<Example>,
}

/// An English or Japanese word for a Chinese expression.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Word {
    pub word: String,
    /// What it means, in one line; empty until it is known.
    pub meaning: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Example {
    /// In the other language.
    pub text: String,
    pub chinese: String,
}

/// What a text is, before anything is looked up on the net.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Nothing,
    /// One English word or a phrase that is among the plug-in's words.
    Known(Entry),
    /// The words of a name in code that are worth looking up, one to three: `isIdempotent`, `user_quota_exceeded`. Or Japanese
    /// words that sound alike, where only the sound was asked for.
    Parts(Vec<Entry>),
    /// One English or Japanese word that is not among them, or a phrase of two or three. It is not to be sent without a look at
    /// `terms::at_once`: a phrase may be a sentence.
    Unknown(String),
    /// Chinese to find English or Japanese for. It may be a Japanese word as well.
    Chinese(String),
    /// A sentence, or anything else a dictionary has nothing to say on.
    Other,
}

/// What a word is said in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voice {
    English(Accent),
    Japanese,
    Chinese,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Accent {
    Uk,
    #[default]
    Us,
}
