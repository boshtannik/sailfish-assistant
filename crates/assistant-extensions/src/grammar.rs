//! Experimental grammatical-feature checks for natural-language templates.
//!
//! This module is intentionally isolated from the permissive matcher: templates
//! should continue accepting broad real-world input, while this layer can be
//! used by constrained generation, diagnostics and future compiler checks.
//!
//! Prototype rules:
//! - article agreement (`a`/`an` by following sound, `the` neutral)
//! - determiner/number compatibility and determiner-slot conflicts
//! - subject/auxiliary number agreement
//! - small frame-specific collocation constraints (prepositions/verbs)

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const ARTICLE_A: &str = "a";
pub const ARTICLE_AN: &str = "an";
pub const ARTICLE_THE: &str = "the";

pub const AUX_IS: &str = "is";
pub const AUX_ARE: &str = "are";
pub const AUX_WAS: &str = "was";
pub const AUX_WERE: &str = "were";
pub const AUX_HAS: &str = "has";
pub const AUX_HAVE: &str = "have";
pub const AUX_DOES: &str = "does";
pub const AUX_DO: &str = "do";
pub const WORD_DID: &str = "did";

pub const WORD_ALL: &str = "all";
pub const WORD_BOTH: &str = "both";
pub const WORD_MY: &str = "my";
pub const WORD_YOUR: &str = "your";
pub const WORD_HIS: &str = "his";
pub const WORD_HER: &str = "her";
pub const WORD_ITS: &str = "its";
pub const WORD_OUR: &str = "our";
pub const WORD_THEIR: &str = "their";
pub const WORD_THIS: &str = "this";
pub const WORD_THAT: &str = "that";
pub const WORD_THESE: &str = "these";
pub const WORD_THOSE: &str = "those";
pub const WORD_EVERY: &str = "every";
pub const WORD_EACH: &str = "each";
pub const WORD_SOME: &str = "some";
pub const WORD_ANY: &str = "any";
pub const WORD_NO: &str = "no";

pub const FRAME_NAME_TIMER_TITLE: &str = "timer_title";
pub const FRAME_NAME_TIMER_CREATE: &str = "timer_create";
pub const FRAME_NAME_TIMER_LIST: &str = "timer_list";
pub const FRAME_NAME_WAKE_UP: &str = "wake_up";
pub const FRAME_NAME_NOTE_APPEND: &str = "note_append";
pub const FRAME_NAME_NOTE_REMOVE: &str = "note_remove";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameId {
    TimerTitle,
    TimerCreate,
    TimerList,
    WakeUp,
    NoteAppend,
    NoteRemove,
}

impl FrameId {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TimerTitle => FRAME_NAME_TIMER_TITLE,
            Self::TimerCreate => FRAME_NAME_TIMER_CREATE,
            Self::TimerList => FRAME_NAME_TIMER_LIST,
            Self::WakeUp => FRAME_NAME_WAKE_UP,
            Self::NoteAppend => FRAME_NAME_NOTE_APPEND,
            Self::NoteRemove => FRAME_NAME_NOTE_REMOVE,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            FRAME_NAME_TIMER_TITLE => Some(Self::TimerTitle),
            FRAME_NAME_TIMER_CREATE => Some(Self::TimerCreate),
            FRAME_NAME_TIMER_LIST => Some(Self::TimerList),
            FRAME_NAME_WAKE_UP => Some(Self::WakeUp),
            FRAME_NAME_NOTE_APPEND => Some(Self::NoteAppend),
            FRAME_NAME_NOTE_REMOVE => Some(Self::NoteRemove),
            _ => None,
        }
    }
}

const SILENT_H_PREFIXES: &[&str] = &["hour", "honest", "honor", "honour", "heir"];
const CONSONANT_UNI_PREFIXES: &[&str] = &["unim", "unin", "unid", "unif"];
const CONSONANT_VOWEL_PREFIXES: &[&str] = &[
    "user",
    "useful",
    "usual",
    "european",
    "eulogy",
    "one",
    "once",
    "ubiquitous",
    "ukulele",
    "uranium",
    "unanimous",
];
const VOWEL_DIGIT_PREFIXES: &[&str] = &["8", "11", "18"];
const VOWEL_CHARS: &[char] = &['a', 'e', 'i', 'o', 'u'];
const INITIALISM_VOWEL_LETTERS: &[char] = &['F', 'H', 'L', 'M', 'N', 'R', 'S', 'X'];
const COPULA_AUXILIARIES: &[&str] = &[AUX_IS, AUX_ARE, AUX_WAS, AUX_WERE];
const ALL_AUXILIARIES: &[&str] = &[
    AUX_IS, AUX_ARE, AUX_WAS, AUX_WERE, AUX_HAS, AUX_HAVE, AUX_DOES, AUX_DO,
];
const INDEFINITE_ARTICLES: &[&str] = &[ARTICLE_A, ARTICLE_AN];
const POSSESSIVE_WORDS: &[&str] = &[
    WORD_MY, WORD_YOUR, WORD_HIS, WORD_HER, WORD_ITS, WORD_OUR, WORD_THEIR,
];
const DEMONSTRATIVE_SINGULAR: &[&str] = &[WORD_THIS, WORD_THAT];
const DEMONSTRATIVE_PLURAL: &[&str] = &[WORD_THESE, WORD_THOSE];
const UNIVERSAL_SINGULAR: &[&str] = &[WORD_EVERY, WORD_EACH];
const QUANTIFIER_WORDS: &[&str] = &[WORD_SOME, WORD_ANY, WORD_NO];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Number {
    Singular,
    Plural,
    Mass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Animacy {
    Animate,
    Inanimate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NounFeatures {
    pub number: Number,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animacy: Option<Animacy>,
}

impl NounFeatures {
    pub fn singular() -> Self {
        Self {
            number: Number::Singular,
            animacy: None,
        }
    }

    pub fn plural() -> Self {
        Self {
            number: Number::Plural,
            animacy: None,
        }
    }

    pub fn mass() -> Self {
        Self {
            number: Number::Mass,
            animacy: None,
        }
    }

    pub fn with_animacy(mut self, animacy: Animacy) -> Self {
        self.animacy = Some(animacy);
        self
    }
}

/// Feature annotation for a lexical word. All fields are optional so packs
/// can annotate only what matters for their domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct WordFeatures {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vowel_sound: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animacy: Option<Animacy>,
}

pub type FeatureTable = BTreeMap<String, WordFeatures>;

/// Host-provided feature overrides for words whose pronunciation/behaviour is
/// irregular. Local `[features]` entries override these entries.
pub fn standard_word_features() -> FeatureTable {
    let entries = [
        ("hour", true),
        ("honest", true),
        ("honor", true),
        ("honour", true),
        ("heir", true),
        ("university", false),
        ("unit", false),
        ("unique", false),
        ("user", false),
        ("useful", false),
        ("usual", false),
        ("one", false),
        ("once", false),
    ];
    entries
        .into_iter()
        .map(|(word, vowel_sound)| {
            (
                word.to_string(),
                WordFeatures {
                    vowel_sound: Some(vowel_sound),
                    ..WordFeatures::default()
                },
            )
        })
        .collect()
}

/// Merge host standard overrides with a pack's `[features]` table (local wins).
pub fn merged_feature_table(local: &FeatureTable) -> FeatureTable {
    let mut merged = standard_word_features();
    for (word, features) in local {
        merged.insert(word.to_lowercase(), *features);
    }
    merged
}

pub fn word_features<'a>(table: &'a FeatureTable, word: &str) -> Option<&'a WordFeatures> {
    table.get(&word.trim().to_lowercase())
}

pub fn noun_features_for_word(word: &str, table: &FeatureTable) -> Option<NounFeatures> {
    let features = word_features(table, word)?;
    Some(NounFeatures {
        number: features.number?,
        animacy: features.animacy,
    })
}

/// Return the indefinite article (`a` or `an`) appropriate before `next_word`.
///
/// This is a practical English-sound heuristic, not a pronunciation
/// dictionary. Exceptions that matter in commands are listed explicitly.
pub fn indefinite_article_for(next_word: &str) -> &'static str {
    if starts_with_vowel_sound(next_word) {
        "an"
    } else {
        "a"
    }
}

pub fn check_article_agreement(article: &str, next_word: &str) -> Result<(), String> {
    let article = article.trim().to_lowercase();
    match article.as_str() {
        ARTICLE_THE => Ok(()),
        ARTICLE_A | ARTICLE_AN => {
            let expected = indefinite_article_for(next_word);
            if article == expected {
                Ok(())
            } else {
                Err(format!(
                    "article `{article}` does not agree with `{next_word}`; expected `{expected}`"
                ))
            }
        }
        other => Err(format!("`{other}` is not an English article")),
    }
}

pub fn indefinite_article_for_word(next_word: &str, table: &FeatureTable) -> &'static str {
    if let Some(features) = word_features(table, next_word) {
        if let Some(vowel_sound) = features.vowel_sound {
            return if vowel_sound { ARTICLE_AN } else { ARTICLE_A };
        }
    }
    indefinite_article_for(next_word)
}

pub fn check_article_agreement_with_features(
    article: &str,
    next_word: &str,
    table: &FeatureTable,
) -> Result<(), String> {
    let article = article.trim().to_lowercase();
    match article.as_str() {
        ARTICLE_THE => Ok(()),
        ARTICLE_A | ARTICLE_AN => {
            let expected = indefinite_article_for_word(next_word, table);
            if article == expected {
                Ok(())
            } else {
                Err(format!(
                    "article `{article}` does not agree with `{next_word}`; expected `{expected}`"
                ))
            }
        }
        other => Err(format!("`{other}` is not an English article")),
    }
}

/// Heuristic for whether an English word begins with a vowel sound.
pub fn starts_with_vowel_sound(word: &str) -> bool {
    let lower = word.trim().to_lowercase();
    if lower.is_empty() {
        return false;
    }
    // Initialisms pronounced letter-by-letter: `an F`, `an X`, `an MRI`.
    if word
        .trim()
        .chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_uppercase())
        && word
            .trim()
            .chars()
            .take(2)
            .all(|ch| ch.is_ascii_uppercase())
        && !matches!(
            word.trim().chars().next(),
            Some('A' | 'E' | 'I' | 'O' | 'U')
        )
    {
        // Acronym like `FBI` / `MRI`: pronounced with a vowel letter name
        // (ef, em, en, es, ex, el, ar, es...). Treat letters whose spoken
        // name starts with a vowel sound as `an`.
        return word
            .trim()
            .chars()
            .next()
            .is_some_and(|letter| INITIALISM_VOWEL_LETTERS.contains(&letter));
    }
    if SILENT_H_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    {
        return true;
    }
    if lower.starts_with("uni")
        && !CONSONANT_UNI_PREFIXES
            .iter()
            .any(|prefix| lower.starts_with(prefix))
    {
        // university, unit, unique, uniform, union, universe, unicorn
        return false;
    }
    if CONSONANT_VOWEL_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    {
        return false;
    }
    if VOWEL_DIGIT_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    {
        return true;
    }
    lower
        .chars()
        .next()
        .is_some_and(|letter| VOWEL_CHARS.contains(&letter))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NumberRequirement {
    Any,
    SingularOnly,
    PluralOnly,
    PluralOrMass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeterminerKind {
    Predeterminer,
    Article,
    Possessive,
    Demonstrative,
    UniversalSingular,
    Quantifier,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DeterminerInfo {
    kind: DeterminerKind,
    number: NumberRequirement,
}

pub fn is_determiner(word: &str) -> bool {
    determiner_info(word).is_some()
}

fn determiner_info(word: &str) -> Option<DeterminerInfo> {
    let word_lower = word.trim().to_lowercase();
    let info = match word_lower.as_str() {
        WORD_ALL => DeterminerInfo {
            kind: DeterminerKind::Predeterminer,
            number: NumberRequirement::PluralOrMass,
        },
        WORD_BOTH => DeterminerInfo {
            kind: DeterminerKind::Predeterminer,
            number: NumberRequirement::PluralOnly,
        },
        ARTICLE_A | ARTICLE_AN => DeterminerInfo {
            kind: DeterminerKind::Article,
            number: NumberRequirement::SingularOnly,
        },
        ARTICLE_THE => DeterminerInfo {
            kind: DeterminerKind::Article,
            number: NumberRequirement::Any,
        },
        _ if POSSESSIVE_WORDS.contains(&word_lower.as_str()) => DeterminerInfo {
            kind: DeterminerKind::Possessive,
            number: NumberRequirement::Any,
        },
        _ if DEMONSTRATIVE_SINGULAR.contains(&word_lower.as_str()) => DeterminerInfo {
            kind: DeterminerKind::Demonstrative,
            number: NumberRequirement::SingularOnly,
        },
        _ if DEMONSTRATIVE_PLURAL.contains(&word_lower.as_str()) => DeterminerInfo {
            kind: DeterminerKind::Demonstrative,
            number: NumberRequirement::PluralOnly,
        },
        _ if UNIVERSAL_SINGULAR.contains(&word_lower.as_str()) => DeterminerInfo {
            kind: DeterminerKind::UniversalSingular,
            number: NumberRequirement::SingularOnly,
        },
        _ if QUANTIFIER_WORDS.contains(&word_lower.as_str()) => DeterminerInfo {
            kind: DeterminerKind::Quantifier,
            number: NumberRequirement::PluralOrMass,
        },
        _ => return None,
    };
    Some(info)
}

/// Check a determiner phrase before `noun` (e.g. `["all", "the"]`, `["a"]`,
/// `["these"]`) against noun number and article sound agreement.
pub fn check_determiner_phrase(
    determiners: &[&str],
    noun: &str,
    noun_features: NounFeatures,
) -> Result<(), String> {
    check_determiner_phrase_with_features(determiners, noun, noun_features, &FeatureTable::new())
}

pub fn check_determiner_phrase_with_features(
    determiners: &[&str],
    noun: &str,
    noun_features: NounFeatures,
    table: &FeatureTable,
) -> Result<(), String> {
    let mut infos = Vec::new();
    for word in determiners {
        if word.trim().is_empty() {
            continue;
        }
        let info =
            determiner_info(word).ok_or_else(|| format!("`{word}` is not a known determiner"))?;
        infos.push((word.trim().to_lowercase(), info));
    }
    if infos.is_empty() {
        return Ok(());
    }
    let mut predeterminers = 0usize;
    let mut central = 0usize;
    let mut central_word: Option<String> = None;
    let mut central_kind: Option<DeterminerKind> = None;
    let mut seen_central = false;
    for (word, info) in &infos {
        match info.kind {
            DeterminerKind::Predeterminer => {
                predeterminers += 1;
                if seen_central {
                    return Err(format!(
                        "predeterminer `{word}` must come before the central determiner"
                    ));
                }
                check_number_requirement(word, info.number, noun, noun_features)?;
            }
            _ => {
                central += 1;
                if seen_central {
                    return Err(format!(
                        "conflicting determiners: `{word}` cannot combine with `{}`",
                        central_word.as_deref().unwrap_or("determiner")
                    ));
                }
                seen_central = true;
                central_word = Some(word.clone());
                central_kind = Some(info.kind);
                check_number_requirement(word, info.number, noun, noun_features)?;
                if info.kind == DeterminerKind::Article {
                    check_article_agreement_with_features(word, noun, table)?;
                }
            }
        }
    }
    if predeterminers > 1 {
        return Err("at most one predeterminer is allowed".to_string());
    }
    if central > 1 {
        return Err("at most one central determiner is allowed".to_string());
    }
    if central_kind == Some(DeterminerKind::Article)
        && central_word
            .as_deref()
            .is_some_and(|word| INDEFINITE_ARTICLES.contains(&word))
        && predeterminers > 0
    {
        return Err("predeterminers cannot combine with indefinite article `a`/`an`".to_string());
    }
    Ok(())
}

fn check_number_requirement(
    word: &str,
    requirement: NumberRequirement,
    noun: &str,
    noun_features: NounFeatures,
) -> Result<(), String> {
    let ok = match requirement {
        NumberRequirement::Any => true,
        NumberRequirement::SingularOnly => noun_features.number == Number::Singular,
        NumberRequirement::PluralOnly => noun_features.number == Number::Plural,
        NumberRequirement::PluralOrMass => {
            matches!(noun_features.number, Number::Plural | Number::Mass)
        }
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "determiner `{word}` does not agree with `{noun}` ({:?})",
            noun_features.number
        ))
    }
}

pub fn is_copula_auxiliary(word: &str) -> bool {
    let word = word.trim().to_lowercase();
    COPULA_AUXILIARIES.contains(&word.as_str())
}

pub fn is_auxiliary(word: &str) -> bool {
    let word = word.trim().to_lowercase();
    ALL_AUXILIARIES.contains(&word.as_str())
}

pub fn check_subject_auxiliary(
    subject_features: NounFeatures,
    auxiliary: &str,
) -> Result<(), String> {
    let auxiliary = auxiliary.trim().to_lowercase();
    let singular = matches!(subject_features.number, Number::Singular | Number::Mass);
    let ok = match auxiliary.as_str() {
        AUX_IS | AUX_WAS | AUX_HAS | AUX_DOES => singular,
        AUX_ARE | AUX_WERE | AUX_HAVE | AUX_DO => !singular,
        _ => return Err(format!("`{auxiliary}` is not a known auxiliary verb")),
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "auxiliary `{auxiliary}` does not agree with subject number {:?}",
            subject_features.number
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameConstraint {
    pub name: &'static str,
    pub allowed_prepositions: &'static [&'static str],
    pub allowed_verbs: &'static [&'static str],
}

pub const FRAME_TIMER_TITLE: FrameConstraint = FrameConstraint {
    name: FRAME_NAME_TIMER_TITLE,
    allowed_prepositions: &["to", "for", "about"],
    allowed_verbs: &[],
};

pub const FRAME_TIMER_CREATE: FrameConstraint = FrameConstraint {
    name: FRAME_NAME_TIMER_CREATE,
    allowed_prepositions: &["to", "for", "about"],
    allowed_verbs: &["set", "start", "create", "make", "schedule"],
};

pub const FRAME_TIMER_LIST: FrameConstraint = FrameConstraint {
    name: FRAME_NAME_TIMER_LIST,
    allowed_prepositions: &[],
    allowed_verbs: &["show", "list", "display", "give", "tell"],
};

pub const FRAME_WAKE_UP: FrameConstraint = FrameConstraint {
    name: FRAME_NAME_WAKE_UP,
    allowed_prepositions: &["at", "in", "after", "for"],
    allowed_verbs: &[],
};

pub const FRAME_NOTE_APPEND: FrameConstraint = FrameConstraint {
    name: FRAME_NAME_NOTE_APPEND,
    allowed_prepositions: &["to", "into", "with", "by", "about", "that"],
    allowed_verbs: &["add", "append", "extend", "write", "put", "insert"],
};

pub const FRAME_NOTE_REMOVE: FrameConstraint = FrameConstraint {
    name: FRAME_NAME_NOTE_REMOVE,
    allowed_prepositions: &["from"],
    allowed_verbs: &["delete", "remove", "erase", "clear", "subtract"],
};

pub fn frame_constraint(frame: FrameId) -> FrameConstraint {
    match frame {
        FrameId::TimerTitle => FRAME_TIMER_TITLE,
        FrameId::TimerCreate => FRAME_TIMER_CREATE,
        FrameId::TimerList => FRAME_TIMER_LIST,
        FrameId::WakeUp => FRAME_WAKE_UP,
        FrameId::NoteAppend => FRAME_NOTE_APPEND,
        FrameId::NoteRemove => FRAME_NOTE_REMOVE,
    }
}

pub fn check_frame_preposition(frame: FrameId, preposition: &str) -> Result<(), String> {
    let constraint = frame_constraint(frame);
    let preposition = preposition.trim().to_lowercase();
    if constraint
        .allowed_prepositions
        .iter()
        .any(|allowed| *allowed == preposition)
    {
        Ok(())
    } else {
        Err(format!(
            "preposition `{preposition}` is not allowed in frame `{}` (allowed: {})",
            constraint.name,
            constraint.allowed_prepositions.join(", ")
        ))
    }
}

pub fn check_frame_verb(frame: FrameId, verb: &str) -> Result<(), String> {
    let constraint = frame_constraint(frame);
    let verb = verb.trim().to_lowercase();
    if constraint.allowed_verbs.is_empty()
        || constraint
            .allowed_verbs
            .iter()
            .any(|allowed| *allowed == verb)
    {
        Ok(())
    } else {
        Err(format!(
            "verb `{verb}` is not allowed in frame `{}` (allowed: {})",
            constraint.name,
            constraint.allowed_verbs.join(", ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn article_agreement_follows_sound_not_only_letter() {
        assert_eq!(indefinite_article_for("timer"), "a");
        assert_eq!(indefinite_article_for("alarm"), "an");
        assert_eq!(indefinite_article_for("hour"), "an");
        assert_eq!(indefinite_article_for("university"), "a");
        assert_eq!(indefinite_article_for("user"), "a");
        assert!(check_article_agreement("a", "timer").is_ok());
        assert!(check_article_agreement("an", "alarm").is_ok());
        assert!(check_article_agreement("an", "hour").is_ok());
        assert!(check_article_agreement("a", "hour").is_err());
        assert!(check_article_agreement("an", "timer").is_err());
        assert!(check_article_agreement("a", "university").is_ok());
        assert!(check_article_agreement("an", "user").is_err());
        assert!(check_article_agreement("the", "timer").is_ok());
    }

    #[test]
    fn determiner_number_and_slot_constraints() {
        let singular = NounFeatures::singular();
        let plural = NounFeatures::plural();
        let mass = NounFeatures::mass();

        assert!(check_determiner_phrase(&["a"], "timer", singular).is_ok());
        assert!(check_determiner_phrase(&["an"], "alarm", singular).is_ok());
        assert!(check_determiner_phrase(&["a"], "alarm", singular).is_err());
        assert!(check_determiner_phrase(&["a"], "timers", plural).is_err());
        assert!(check_determiner_phrase(&["the"], "timer", singular).is_ok());
        assert!(check_determiner_phrase(&["this"], "timer", singular).is_ok());
        assert!(check_determiner_phrase(&["this"], "timers", plural).is_err());
        assert!(check_determiner_phrase(&["these"], "timers", plural).is_ok());
        assert!(check_determiner_phrase(&["these"], "timer", singular).is_err());
        assert!(check_determiner_phrase(&["every"], "timer", singular).is_ok());
        assert!(check_determiner_phrase(&["every"], "timers", plural).is_err());
        assert!(check_determiner_phrase(&["all"], "timers", plural).is_ok());
        assert!(check_determiner_phrase(&["all"], "water", mass).is_ok());
        assert!(check_determiner_phrase(&["all"], "timer", singular).is_err());
        assert!(check_determiner_phrase(&["some"], "timers", plural).is_ok());
        assert!(check_determiner_phrase(&["some"], "water", mass).is_ok());
        assert!(check_determiner_phrase(&["some"], "timer", singular).is_err());
        assert!(check_determiner_phrase(&["all", "the"], "timers", plural).is_ok());
        assert!(check_determiner_phrase(&["all", "my"], "timers", plural).is_ok());
        assert!(check_determiner_phrase(&["all", "a"], "timers", plural).is_err());
        assert!(check_determiner_phrase(&["the", "my"], "timers", plural).is_err());
        assert!(check_determiner_phrase(&["some", "her"], "timer", singular).is_err());
    }

    #[test]
    fn subject_auxiliary_number_agreement() {
        assert!(check_subject_auxiliary(NounFeatures::singular(), "is").is_ok());
        assert!(check_subject_auxiliary(NounFeatures::singular(), "are").is_err());
        assert!(check_subject_auxiliary(NounFeatures::plural(), "are").is_ok());
        assert!(check_subject_auxiliary(NounFeatures::plural(), "is").is_err());
        assert!(check_subject_auxiliary(NounFeatures::mass(), "is").is_ok());
    }

    #[test]
    fn feature_annotations_override_heuristics_and_feed_noun_features() {
        let mut table = standard_word_features();
        assert_eq!(indefinite_article_for_word("hour", &table), "an");
        assert_eq!(indefinite_article_for_word("university", &table), "a");
        assert!(check_article_agreement_with_features("an", "hour", &table).is_ok());
        assert!(check_article_agreement_with_features("an", "algorithm", &table).is_ok());

        table.insert(
            "timer".to_string(),
            WordFeatures {
                number: Some(Number::Singular),
                vowel_sound: Some(false),
                animacy: Some(Animacy::Inanimate),
            },
        );
        table.insert(
            "timers".to_string(),
            WordFeatures {
                number: Some(Number::Plural),
                vowel_sound: Some(false),
                animacy: Some(Animacy::Inanimate),
            },
        );
        table.insert(
            "alarm".to_string(),
            WordFeatures {
                number: Some(Number::Singular),
                vowel_sound: Some(true),
                animacy: Some(Animacy::Inanimate),
            },
        );
        let timer = noun_features_for_word("timer", &table).unwrap();
        assert_eq!(timer.number, Number::Singular);
        assert_eq!(timer.animacy, Some(Animacy::Inanimate));
        assert!(check_determiner_phrase_with_features(&["a"], "timer", timer, &table).is_ok());
        assert!(check_determiner_phrase_with_features(&["an"], "timer", timer, &table).is_err());
        assert!(check_determiner_phrase_with_features(&["all"], "timer", timer, &table).is_err());
        let timers = noun_features_for_word("timers", &table).unwrap();
        assert_eq!(timers.number, Number::Plural);
        assert!(
            check_determiner_phrase_with_features(&["all", "the"], "timers", timers, &table)
                .is_ok()
        );
        let alarm = noun_features_for_word("alarm", &table).unwrap();
        assert!(check_determiner_phrase_with_features(&["an"], "alarm", alarm, &table).is_ok());

        let merged = merged_feature_table(&table);
        assert_eq!(
            word_features(&merged, "timer").unwrap().number,
            Some(Number::Singular)
        );
        assert_eq!(
            word_features(&merged, "hour").unwrap().vowel_sound,
            Some(true)
        );
    }

    #[test]
    fn frame_collocations_prune_odd_prepositions_and_verbs() {
        for prep in ["to", "for", "about"] {
            assert!(
                check_frame_preposition(FrameId::TimerTitle, prep).is_ok(),
                "{prep}"
            );
        }
        for prep in ["towards", "regarding", "concerning", "into"] {
            assert!(
                check_frame_preposition(FrameId::TimerTitle, prep).is_err(),
                "{prep}"
            );
        }
        for prep in ["at", "in", "after", "for"] {
            assert!(
                check_frame_preposition(FrameId::WakeUp, prep).is_ok(),
                "{prep}"
            );
        }
        for prep in ["on", "until", "since", "from"] {
            assert!(
                check_frame_preposition(FrameId::WakeUp, prep).is_err(),
                "{prep}"
            );
        }
        for verb in ["show", "list", "display", "give", "tell"] {
            assert!(check_frame_verb(FrameId::TimerList, verb).is_ok(), "{verb}");
        }
        assert!(check_frame_verb(FrameId::TimerList, "launch").is_err());
        for verb in ["set", "start", "create", "make", "schedule"] {
            assert!(
                check_frame_verb(FrameId::TimerCreate, verb).is_ok(),
                "{verb}"
            );
        }
        assert!(check_frame_verb(FrameId::TimerCreate, "launch").is_err());
        assert!(check_frame_preposition(FrameId::TimerCreate, "for").is_ok());
        assert!(check_frame_preposition(FrameId::TimerCreate, "towards").is_err());
        assert!(check_frame_preposition(FrameId::NoteRemove, "from").is_ok());
        assert!(check_frame_preposition(FrameId::NoteRemove, "to").is_err());
        assert!(check_frame_verb(FrameId::NoteRemove, "remove").is_ok());
        assert!(check_frame_verb(FrameId::NoteRemove, "delay").is_err());
        assert!(check_frame_verb(FrameId::NoteAppend, "append").is_ok());
        assert!(check_frame_verb(FrameId::NoteAppend, "extend").is_ok());
    }
}
