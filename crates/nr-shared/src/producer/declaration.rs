use serde::{Deserialize, Serialize};

use crate::model::{ContentKind, EngineClass, Feature, Format, FormatSpec, Verb};

/// What a producer accepts and what it outputs, as it registers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Declaration {
    /// Its input: a step of a task (a scraper) or a step's file (a parser).
    pub accepts: Accepts,
    /// The files it produces, each stored as the artifact of that format.
    pub outputs: Vec<FormatSpec>,
}

/// The input of a producer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "input", rename_all = "snake_case")]
pub enum Accepts {
    /// A step of a task (a scraper of this class).
    Step {
        /// The scraper's class.
        class: EngineClass,
        /// The features a step may ask of it.
        features: Vec<Feature>,
        /// The action verbs it can run on the page.
        #[serde(default)]
        acts: Vec<Verb>,
        /// The kinds of file it may store a reply as.
        kinds: Vec<ContentKind>,
    },
    /// A step's file (a parser): each kind it accepts, with the formats it makes of it.
    Content {
        /// The kinds it accepts, in its order of preference.
        kinds: Vec<AcceptedKind>,
    },
}

/// A kind of file a parser accepts, and the formats it makes of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AcceptedKind {
    /// The kind (one a scraper may output, by name).
    #[serde(rename = "kind")]
    pub content: ContentKind,
    /// The formats it makes of a file of that kind, each one of its outputs.
    pub makes: Vec<Format>,
}

impl Declaration {
    /// A scraper's declaration, running no action: its reply stored as a file of one of `kinds`.
    pub fn scraper(
        class: EngineClass,
        features: Vec<Feature>,
        kinds: Vec<ContentKind>,
        outputs: Vec<FormatSpec>,
    ) -> Self {
        Self {
            accepts: Accepts::Step {
                class,
                features,
                acts: Vec::new(),
                kinds,
            },
            outputs,
        }
    }

    /// The same, running the action verbs `acts`.
    #[must_use]
    pub fn acting(mut self, verbs: &[Verb]) -> Self {
        if let Accepts::Step { acts, .. } = &mut self.accepts {
            *acts = verbs.to_vec();
        }
        self
    }

    /// A parser's declaration: each kind it accepts, with the formats it makes of it as it declares
    /// them.
    pub fn parser(reads: impl IntoIterator<Item = (ContentKind, Vec<FormatSpec>)>) -> Self {
        let mut kinds: Vec<AcceptedKind> = Vec::new();
        let mut outputs: Vec<FormatSpec> = Vec::new();
        for (kind, made) in reads {
            let at = kinds
                .iter()
                .position(|accepted| accepted.content == kind)
                .unwrap_or_else(|| {
                    kinds.push(AcceptedKind {
                        content: kind,
                        makes: Vec::new(),
                    });
                    kinds.len() - 1
                });
            for spec in made {
                if !kinds[at].makes.contains(&spec.format) {
                    kinds[at].makes.push(spec.format.clone());
                }
                if !outputs.iter().any(|o| o.format == spec.format) {
                    outputs.push(spec);
                }
            }
        }
        Self {
            accepts: Accepts::Content { kinds },
            outputs,
        }
    }

    /// Narrow it to what `other`, another live instance of the same scraper kind, can do too: the
    /// features, verbs, kinds of file and outputs both declare (owner, 2026-12-06: during a rolling
    /// deploy a step goes to whichever instance takes it). Its class stays: a kind's class is its
    /// assembly's.
    pub fn narrow_to(&mut self, other: &Declaration) {
        if let (
            Accepts::Step {
                features,
                acts,
                kinds,
                ..
            },
            Accepts::Step {
                features: theirs,
                acts: their_acts,
                kinds: their_kinds,
                ..
            },
        ) = (&mut self.accepts, &other.accepts)
        {
            features.retain(|f| theirs.contains(f));
            acts.retain(|v| their_acts.contains(v));
            kinds.retain(|k| their_kinds.contains(k));
        }
        self.outputs.retain(|o| other.outputs(&o.format));
    }

    /// Whether it outputs `format`.
    pub fn outputs(&self, format: &Format) -> bool {
        self.output(format).is_some()
    }

    /// The declared properties of an output.
    pub fn output(&self, format: &Format) -> Option<&FormatSpec> {
        self.outputs.iter().find(|o| &o.format == format)
    }

    /// The names of its outputs.
    pub fn output_names(&self) -> Vec<Format> {
        self.outputs.iter().map(|o| o.format.clone()).collect()
    }

    /// The step features it supports (none for a file producer).
    pub fn features(&self) -> &[Feature] {
        match &self.accepts {
            Accepts::Step { features, .. } => features,
            Accepts::Content { .. } => &[],
        }
    }

    /// The action verbs it runs (none for a file producer).
    pub fn acts(&self) -> &[Verb] {
        match &self.accepts {
            Accepts::Step { acts, .. } => acts,
            Accepts::Content { .. } => &[],
        }
    }

    /// The class of a step producer (a scraper).
    pub fn class(&self) -> Option<EngineClass> {
        match self.accepts {
            Accepts::Step { class, .. } => Some(class),
            Accepts::Content { .. } => None,
        }
    }

    /// The kinds of file a scraper may store its reply as (none for a parser).
    pub fn kinds(&self) -> &[ContentKind] {
        match &self.accepts {
            Accepts::Step { kinds, .. } => kinds,
            Accepts::Content { .. } => &[],
        }
    }

    /// The kinds a parser accepts, each with the formats it makes of it (none for a scraper).
    pub fn accepted(&self) -> &[AcceptedKind] {
        match &self.accepts {
            Accepts::Content { kinds } => kinds,
            Accepts::Step { .. } => &[],
        }
    }

    /// Whether it makes `format` of a file of the kind `kind`.
    pub fn makes(&self, kind: &ContentKind, format: &Format) -> bool {
        self.accepted()
            .iter()
            .any(|accepted| accepted.content == *kind && accepted.makes.contains(format))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/producer/declaration.rs"]
mod tests;
