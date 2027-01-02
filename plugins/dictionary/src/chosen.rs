//! Who translates and into what, by what the person set and what there is on this computer. It has neither a text nor a key in
//! it: a copy stands in a file, for the result list asks before the record with the settings is told.

use ai_line::who::Who;
use serde::{Deserialize, Serialize};

use crate::kept::Kept;
use crate::kinds::Lang;
use crate::translate::{By, Into, To};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chosen {
    /// Passages are translated.
    pub on: bool,
    /// A sentence in the person's own language is offered to be translated when it was copied.
    pub own: bool,
    /// What [`By::id`] says, or none for whoever there is.
    pub by: Option<String>,
    /// Those there is a key of.
    keyed: Vec<Who>,
    /// Those nobody was signed in to the last time.
    out: Vec<Who>,
    /// The language chosen last, and those to choose from with one key.
    to: String,
    usual: Vec<String>,
}

impl Default for Chosen {
    fn default() -> Chosen {
        Chosen::of(&Kept::default())
    }
}

impl Chosen {
    pub fn of(kept: &Kept) -> Chosen {
        let own = &kept.translate;
        Chosen {
            // Who wanted nothing sent before there was this has not asked for it.
            on: own.on.unwrap_or(kept.online),
            own: !own.only_others,
            by: own.by.clone(),
            keyed: Who::ALL
                .into_iter()
                .filter(|who| own.key(*who).is_some())
                .collect(),
            out: own.out.clone(),
            to: own.to.clone(),
            usual: own.usual.clone(),
        }
    }

    /// All that can be asked: the programs first, which cost nothing beside the plan.
    pub fn ways(&self, programs: &[Who]) -> Vec<By> {
        let programs = programs.iter().copied().map(By::Program);
        let keys = self.keyed.iter().copied().map(By::Key);
        programs.chain(keys).collect()
    }

    /// The one that is asked. None: there is nobody, or nobody is to be.
    pub fn by(&self, programs: &[Who]) -> Option<By> {
        if !self.on {
            return None;
        }
        let ways = self.ways(programs);
        let set = self.by.as_deref().and_then(By::of);
        set.filter(|by| ways.contains(by))
            .or_else(|| self.first(programs))
    }

    /// The one that is asked while the person has chosen none.
    pub fn first(&self, programs: &[Who]) -> Option<By> {
        let ways = self.ways(programs);
        let signed_out = |by: &&By| matches!(by, By::Program(who) if self.out.contains(who));
        let first = ways.iter().find(|by| !signed_out(by));
        first.or(ways.first()).copied()
    }

    /// The languages that are chosen from with one key.
    pub fn usual(&self, lang: Lang) -> Vec<Into> {
        let own = To::own(lang);
        let of = |ids: &[&str]| -> Vec<Into> {
            To::others(lang)
                .filter(|to| ids.contains(&to.id) && *to != own)
                .collect()
        };
        let set: Vec<&str> = self.usual.iter().map(String::as_str).collect();
        let set = of(&set);
        if !set.is_empty() {
            return set;
        }
        // Those this plug-in has a dictionary of.
        of(&[lang.say("en", "zh-Hans"), "ja"])
    }

    pub fn to(&self, lang: Lang) -> Into {
        let usual = self.usual(lang);
        let last = usual.iter().find(|to| to.id == self.to);
        let first = lang.say("en", "zh-Hans");
        let first = usual.iter().find(|to| to.id == first);
        last.or(first).unwrap_or(&usual[0])
    }

    /// The one after [`Chosen::to`], if there is more than one.
    pub fn next(&self, lang: Lang) -> Option<Into> {
        let (usual, to) = (self.usual(lang), self.to(lang));
        let at = usual.iter().position(|one| *one == to)?;
        let next = usual[(at + 1) % usual.len()];
        (next != to).then_some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROGRAMS: &[Who] = &[Who::Claude, Who::Grok];

    #[test]
    fn whoever_is_here_translates_until_the_person_says_who() {
        let mut kept = Kept::default();
        assert_eq!(Chosen::of(&kept).by(&[]), None);
        let claude = Some(By::Program(Who::Claude));
        assert_eq!(Chosen::of(&kept).by(PROGRAMS), claude);
        // A program nobody is signed in to is passed over while there is another.
        kept.translate.out = vec![Who::Claude];
        let chosen = Chosen::of(&kept);
        assert_eq!(chosen.by(PROGRAMS), Some(By::Program(Who::Grok)));
        assert_eq!(chosen.by(&[Who::Claude]), claude);
        kept.translate.set_key(Who::Gemini, "AIzaSyxxxx");
        let gemini = Some(By::Key(Who::Gemini));
        assert_eq!(Chosen::of(&kept).by(&[Who::Claude]), gemini);
        kept.translate.by = Some("key.gemini".into());
        assert_eq!(Chosen::of(&kept).by(PROGRAMS), gemini);
        // The key is gone, and the choice with it.
        kept.translate.set_key(Who::Gemini, "");
        assert_eq!(Chosen::of(&kept).by(PROGRAMS), Some(By::Program(Who::Grok)));
        kept.translate.on = Some(false);
        assert_eq!(Chosen::of(&kept).by(PROGRAMS), None);
    }

    #[test]
    fn who_wanted_nothing_sent_is_asked_first() {
        let mut kept = Kept::default();
        assert!(Chosen::of(&kept).on);
        kept.online = false;
        assert!(!Chosen::of(&kept).on);
        kept.translate.on = Some(true);
        assert!(Chosen::of(&kept).on);
    }

    #[test]
    fn one_key_goes_through_the_usual_languages() {
        let ids = |all: Vec<Into>| all.iter().map(|to| to.id).collect::<Vec<_>>();
        let mut kept = Kept::default();
        let chosen = Chosen::of(&kept);
        assert_eq!(ids(chosen.usual(Lang::Chinese)), ["en", "ja"]);
        assert_eq!(ids(chosen.usual(Lang::English)), ["ja", "zh-Hans"]);
        assert_eq!(chosen.to(Lang::Chinese).id, "en");
        assert_eq!(chosen.to(Lang::English).id, "zh-Hans");
        assert_eq!(chosen.next(Lang::Chinese).unwrap().id, "ja");
        kept.translate.to = "ja".into();
        assert_eq!(Chosen::of(&kept).next(Lang::Chinese).unwrap().id, "en");
        kept.translate.usual = vec!["fr".into(), "gone".into()];
        let chosen = Chosen::of(&kept);
        assert_eq!(chosen.to(Lang::Chinese).id, "fr");
        assert_eq!(chosen.next(Lang::Chinese), None);
        // Another interface, whose own language was the only one.
        (kept.translate.usual, kept.translate.to) = (vec!["en".into()], "en".into());
        assert_eq!(Chosen::of(&kept).to(Lang::English).id, "zh-Hans");
    }

    #[test]
    fn the_file_has_no_key_in_it_and_an_older_one_is_read() {
        let mut kept = Kept::default();
        kept.translate.set_key(Who::Claude, "sk-ant-secret");
        let file = serde_json::to_string(&Chosen::of(&kept)).unwrap();
        assert!(
            !file.contains("secret") && file.contains("claude"),
            "{file}"
        );
        assert_eq!(
            serde_json::from_str::<Chosen>(&file).unwrap(),
            Chosen::of(&kept)
        );
        assert_eq!(
            serde_json::from_str::<Chosen>("{}").unwrap(),
            Chosen::default()
        );
    }
}
