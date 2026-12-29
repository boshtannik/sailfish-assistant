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
        "the" => Ok(()),
        "a" | "an" => {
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
            return if vowel_sound { "an" } else { "a" };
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
        "the" => Ok(()),
        "a" | "an" => {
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
        return matches!(
            word.trim().chars().next(),
            Some('F' | 'H' | 'L' | 'M' | 'N' | 'R' | 'S' | 'X')
        );
    }
    if lower.starts_with("hour")
        || lower.starts_with("honest")
        || lower.starts_with("honor")
        || lower.starts_with("honour")
        || lower.starts_with("heir")
    {
        return true;
    }
    if lower.starts_with("uni")
        && !lower.starts_with("unim")
        && !lower.starts_with("unin")
        && !lower.starts_with("unid")
        && !lower.starts_with("unif")
    {
        // university, unit, unique, uniform, union, universe, unicorn
        return false;
    }
    if lower.starts_with("user")
        || lower.starts_with("useful")
        || lower.starts_with("usual")
        || lower.starts_with("european")
        || lower.starts_with("eulogy")
        || lower.starts_with("one")
        || lower.starts_with("once")
        || lower.starts_with("ubiquitous")
        || lower.starts_with("ukulele")
        || lower.starts_with("uranium")
        || lower.starts_with("unanimous")
    {
        return false;
    }
    if lower.starts_with("8") || lower.starts_with("11") || lower.starts_with("18") {
        return true;
    }
    matches!(lower.chars().next(), Some('a' | 'e' | 'i' | 'o' | 'u'))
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
    let word = word.trim().to_lowercase();
    let info = match word.as_str() {
        "all" => DeterminerInfo {
            kind: DeterminerKind::Predeterminer,
            number: NumberRequirement::PluralOrMass,
        },
        "both" => DeterminerInfo {
            kind: DeterminerKind::Predeterminer,
            number: NumberRequirement::PluralOnly,
        },
        "a" | "an" => DeterminerInfo {
            kind: DeterminerKind::Article,
            number: NumberRequirement::SingularOnly,
        },
        "the" => DeterminerInfo {
            kind: DeterminerKind::Article,
            number: NumberRequirement::Any,
        },
        "my" | "your" | "his" | "her" | "its" | "our" | "their" => DeterminerInfo {
            kind: DeterminerKind::Possessive,
            number: NumberRequirement::Any,
        },
        "this" | "that" => DeterminerInfo {
            kind: DeterminerKind::Demonstrative,
            number: NumberRequirement::SingularOnly,
        },
        "these" | "those" => DeterminerInfo {
            kind: DeterminerKind::Demonstrative,
            number: NumberRequirement::PluralOnly,
        },
        "every" | "each" => DeterminerInfo {
            kind: DeterminerKind::UniversalSingular,
            number: NumberRequirement::SingularOnly,
        },
        "some" | "any" | "no" => DeterminerInfo {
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
            .is_some_and(|word| matches!(word, "a" | "an"))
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

pub fn check_subject_auxiliary(
    subject_features: NounFeatures,
    auxiliary: &str,
) -> Result<(), String> {
    let auxiliary = auxiliary.trim().to_lowercase();
    let singular = matches!(subject_features.number, Number::Singular | Number::Mass);
    let ok = match auxiliary.as_str() {
        "is" | "was" | "has" | "does" => singular,
        "are" | "were" | "have" | "do" => !singular,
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
    name: "timer_title",
    allowed_prepositions: &["to", "for", "about"],
    allowed_verbs: &[],
};

pub const FRAME_TIMER_CREATE: FrameConstraint = FrameConstraint {
    name: "timer_create",
    allowed_prepositions: &["to", "for", "about"],
    allowed_verbs: &["set", "start", "create", "make", "schedule"],
};

pub const FRAME_TIMER_LIST: FrameConstraint = FrameConstraint {
    name: "timer_list",
    allowed_prepositions: &[],
    allowed_verbs: &["show", "list", "display", "give", "tell"],
};

pub const FRAME_WAKE_UP: FrameConstraint = FrameConstraint {
    name: "wake_up",
    allowed_prepositions: &["at", "in", "after", "for"],
    allowed_verbs: &[],
};

pub const FRAME_NOTE_APPEND: FrameConstraint = FrameConstraint {
    name: "note_append",
    allowed_prepositions: &["to", "into", "with", "by", "about", "that"],
    allowed_verbs: &["add", "append", "extend", "write", "put", "insert"],
};

pub const FRAME_NOTE_REMOVE: FrameConstraint = FrameConstraint {
    name: "note_remove",
    allowed_prepositions: &["from"],
    allowed_verbs: &["delete", "remove", "erase", "clear", "subtract"],
};

pub fn frame_constraint(name: &str) -> Option<FrameConstraint> {
    match name {
        "timer_title" => Some(FRAME_TIMER_TITLE),
        "timer_create" => Some(FRAME_TIMER_CREATE),
        "timer_list" => Some(FRAME_TIMER_LIST),
        "wake_up" => Some(FRAME_WAKE_UP),
        "note_append" => Some(FRAME_NOTE_APPEND),
        "note_remove" => Some(FRAME_NOTE_REMOVE),
        _ => None,
    }
}

pub fn check_frame_preposition(frame: &str, preposition: &str) -> Result<(), String> {
    let Some(constraint) = frame_constraint(frame) else {
        return Err(format!("unknown frame `{frame}`"));
    };
    let preposition = preposition.trim().to_lowercase();
    if constraint
        .allowed_prepositions
        .iter()
        .any(|allowed| *allowed == preposition)
    {
        Ok(())
    } else {
        Err(format!(
            "preposition `{preposition}` is not allowed in frame `{frame}` (allowed: {})",
            constraint.allowed_prepositions.join(", ")
        ))
    }
}

pub fn check_frame_verb(frame: &str, verb: &str) -> Result<(), String> {
    let Some(constraint) = frame_constraint(frame) else {
        return Err(format!("unknown frame `{frame}`"));
    };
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
            "verb `{verb}` is not allowed in frame `{frame}` (allowed: {})",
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
                check_frame_preposition("timer_title", prep).is_ok(),
                "{prep}"
            );
        }
        for prep in ["towards", "regarding", "concerning", "into"] {
            assert!(
                check_frame_preposition("timer_title", prep).is_err(),
                "{prep}"
            );
        }
        for prep in ["at", "in", "after", "for"] {
            assert!(check_frame_preposition("wake_up", prep).is_ok(), "{prep}");
        }
        for prep in ["on", "until", "since", "from"] {
            assert!(check_frame_preposition("wake_up", prep).is_err(), "{prep}");
        }
        for verb in ["show", "list", "display", "give", "tell"] {
            assert!(check_frame_verb("timer_list", verb).is_ok(), "{verb}");
        }
        assert!(check_frame_verb("timer_list", "launch").is_err());
        for verb in ["set", "start", "create", "make", "schedule"] {
            assert!(check_frame_verb("timer_create", verb).is_ok(), "{verb}");
        }
        assert!(check_frame_verb("timer_create", "launch").is_err());
        assert!(check_frame_preposition("timer_create", "for").is_ok());
        assert!(check_frame_preposition("timer_create", "towards").is_err());
        assert!(check_frame_preposition("note_remove", "from").is_ok());
        assert!(check_frame_preposition("note_remove", "to").is_err());
        assert!(check_frame_verb("note_remove", "remove").is_ok());
        assert!(check_frame_verb("note_remove", "delay").is_err());
        assert!(check_frame_verb("note_append", "append").is_ok());
        assert!(check_frame_verb("note_append", "extend").is_ok());
    }
}
