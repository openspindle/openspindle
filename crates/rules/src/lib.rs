//! Rules and the one runner every stage of checking shares: admission's command
//! rules, a program's preparation rules and a project's checks are all lists of `Rule`, tested
//! by `run_rules`, which returns their failures; views explain and fix them separately.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// How a broken rule is reported: as an error, which blocks what the rule guards, as a
/// warning, or not at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleSeverity {
    Error,
    Warning,
    Ignore,
}

impl RuleSeverity {
    /// How much of what breaks a rule is reported: an error is reported wherever a warning is.
    fn rank(self) -> u8 {
        match self {
            Self::Ignore => 0,
            Self::Warning => 1,
            Self::Error => 2,
        }
    }

    /// The severity a failure is reported at; None for a rule that is not reported.
    pub fn reported(self) -> Option<ReportedSeverity> {
        match self {
            Self::Error => Some(ReportedSeverity::Error),
            Self::Warning => Some(ReportedSeverity::Warning),
            Self::Ignore => None,
        }
    }
}

/// A severity a failure is reported at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportedSeverity {
    Error,
    #[default]
    Warning,
}

impl From<ReportedSeverity> for RuleSeverity {
    fn from(severity: ReportedSeverity) -> Self {
        match severity {
            ReportedSeverity::Error => Self::Error,
            ReportedSeverity::Warning => Self::Warning,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleUnit {
    #[serde(rename = "mm")]
    Millimetres,
    #[serde(rename = "mm/min")]
    MillimetresPerMinute,
}

/// A rule's limit: its unit, the range a project may set it in, and its default.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RuleLimit {
    pub unit: RuleUnit,
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

/// What one stage of checking hands its rules: the subject a test takes, the change a fix
/// makes (`Infallible` for a stage whose rules offer no fixes), and what a failure's text adds
/// for the stage's views.
pub trait RuleStage {
    /// As rules name their stage: "command", "prepare".
    const NAME: &'static str;
    type Subject;
    type Fix;
    type Details;
}

/// Lines of a program, one-based and inclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RuleLines {
    pub start: u64,
    pub end: u64,
}

/// How a rule fails in one run, as its views need it: at what severity and limit, in which
/// group, its first and worst failing subjects, how often, and on which lines.
#[derive(Debug)]
pub struct RuleFailure<'s, T> {
    pub severity: ReportedSeverity,
    /// The limit it was tested at: the project's, else its default; 0 for a rule without one.
    pub limit: f64,
    /// The group it failed in (`RuleRun::group`); None where each subject fails on its own.
    pub group: Option<String>,
    pub first: &'s T,
    /// The subject that breaks it furthest (`measure`); the first for a rule without a measure.
    pub worst: &'s T,
    /// How many lines break it (`locate`); for a rule without lines, how many subjects.
    pub count: u64,
    /// The lines that break it, in order, consecutive ones merged; empty for a rule without lines.
    pub lines: Vec<RuleLines>,
}

/// What a failure says, as its rule words it, and what its stage adds.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleText<D> {
    /// What goes wrong: "The Z1 ignores M4, so the spindle stays off."
    pub problem: String,
    /// What resolves it where its fixes do not: "Cut at 2,000 mm/min or slower."
    pub advice: Option<String>,
    /// What its worst subject is, as results name it: "fastest", "deepest"; "first" without.
    pub worst: Option<String>,
    pub details: D,
}

impl<D: Default> RuleText<D> {
    pub fn problem(problem: impl Into<String>) -> Self {
        Self { problem: problem.into(), advice: None, worst: None, details: D::default() }
    }
}

/// How a rule words a failure.
pub type Explain<S> =
    for<'s> fn(&RuleFailure<'s, <S as RuleStage>::Subject>) -> RuleText<<S as RuleStage>::Details>;

/// What a rule offers for a failure.
pub type Offer<S> = for<'s> fn(&RuleFailure<'s, <S as RuleStage>::Subject>) -> Vec<<S as RuleStage>::Fix>;

/// A subject with a change made.
pub type Apply<S> = fn(&<S as RuleStage>::Subject, &<S as RuleStage>::Fix) -> <S as RuleStage>::Subject;

/// The program lines a subject breaks a rule on.
pub type Locate<S> = fn(&<S as RuleStage>::Subject) -> Vec<u64>;

/// The changes a rule offers for its failures, and how one is made.
pub struct RuleFixes<S: RuleStage> {
    /// What it offers for a failure, the suggested change first; none where it has nothing to
    /// change.
    pub offer: Offer<S>,
    /// The subject with an offered change made; None where a view makes it (a machine action,
    /// a dialog).
    pub apply: Option<Apply<S>>,
}

/// Something the subjects of one stage keep or break. Running it is `test` alone: whether a
/// subject passes. `locate` and `measure` say where and how far a failing subject breaks it,
/// for its failure; `explain` words a failure and `fixes` offers what changes it, for views. A
/// project sets how a configurable rule is reported, and its limit.
pub struct Rule<S: RuleStage> {
    /// Unique among all rules; a project's settings keep a rule by it.
    id: &'static str,
    /// As settings and results name it: "Max cutting feed", "Spindle reverse (M4)".
    label: &'static str,
    /// What breaks it, and what happens then.
    description: &'static str,
    /// How a failure is reported unless a project sets otherwise.
    severity: RuleSeverity,
    /// Whether a project sets how it is reported, and its limit; otherwise it is always reported
    /// at its own.
    configurable: bool,
    limit: Option<RuleLimit>,
    /// The gates it is one of: a subject that fails a rule of the chain is not tested against
    /// the rules after it in the chain, which assume it passed.
    chain: Option<&'static str>,
    /// Whether a subject keeps the rule, at the limit it is tested at (0 for a rule without one).
    test: fn(&S::Subject, f64) -> bool,
    /// The one-based program lines where a failing subject breaks it.
    locate: Option<Locate<S>>,
    /// How far a failing subject breaks it (its feed, its depth); the furthest is its
    /// failure's worst.
    measure: Option<fn(&S::Subject) -> f64>,
    explain: Explain<S>,
    fixes: Option<RuleFixes<S>>,
}

/// How a project sets one rule: how it is reported, and its limit for a rule with one.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RuleSetting {
    pub severity: RuleSeverity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
}

/// A project's settings by rule id, in the order they were set (as a JS object keeps them); a
/// rule it does not set is reported at its own severity and limit.
pub type RuleSettings = indexmap::IndexMap<String, RuleSetting>;

impl<S: RuleStage> Rule<S> {
    /// A rule whose failures are errors: what it guards is blocked while a subject breaks it. It is
    /// always reported, without a limit, a chain, lines, a measure or fixes, until said otherwise.
    pub fn error(
        id: &'static str,
        label: &'static str,
        description: &'static str,
        test: fn(&S::Subject, f64) -> bool,
        explain: Explain<S>,
    ) -> Self {
        Self::reported(RuleSeverity::Error, id, label, description, test, explain)
    }

    /// A rule whose failures are warnings, as `error` makes one otherwise.
    pub fn warning(
        id: &'static str,
        label: &'static str,
        description: &'static str,
        test: fn(&S::Subject, f64) -> bool,
        explain: Explain<S>,
    ) -> Self {
        Self::reported(RuleSeverity::Warning, id, label, description, test, explain)
    }

    fn reported(
        severity: RuleSeverity,
        id: &'static str,
        label: &'static str,
        description: &'static str,
        test: fn(&S::Subject, f64) -> bool,
        explain: Explain<S>,
    ) -> Self {
        Self {
            id,
            label,
            description,
            severity,
            configurable: false,
            limit: None,
            chain: None,
            test,
            locate: None,
            measure: None,
            explain,
            fixes: None,
        }
    }

    /// The rule, which a project sets how it is reported, and its limit.
    pub fn configurable(self) -> Self {
        Self { configurable: true, ..self }
    }

    /// The rule, tested at a limit.
    pub fn limit(self, limit: RuleLimit) -> Self {
        Self { limit: Some(limit), ..self }
    }

    /// The rule, as one of the gates of `chain`.
    pub fn chain(self, chain: &'static str) -> Self {
        Self { chain: Some(chain), ..self }
    }

    /// The rule, which says on which program lines a failing subject breaks it.
    pub fn locate(self, locate: Locate<S>) -> Self {
        Self { locate: Some(locate), ..self }
    }

    /// The rule, which says how far a failing subject breaks it.
    pub fn measure(self, measure: fn(&S::Subject) -> f64) -> Self {
        Self { measure: Some(measure), ..self }
    }

    /// The rule, which offers `fixes` for its failures.
    pub fn fixes(self, fixes: RuleFixes<S>) -> Self {
        Self { fixes: Some(fixes), ..self }
    }

    /// Unique among all rules; a project's settings keep a rule by it.
    pub fn id(&self) -> &'static str {
        self.id
    }

    /// As settings and results name it.
    pub fn label(&self) -> &'static str {
        self.label
    }

    /// What breaks it, and what happens then.
    pub fn description(&self) -> &'static str {
        self.description
    }

    /// How a failure is reported unless a project sets otherwise.
    pub fn severity(&self) -> RuleSeverity {
        self.severity
    }

    /// Whether a project sets how it is reported, and its limit.
    pub fn is_configurable(&self) -> bool {
        self.configurable
    }

    /// Its limit, for a rule with one.
    pub fn rule_limit(&self) -> Option<RuleLimit> {
        self.limit
    }

    /// The chain of gates it is one of.
    pub fn rule_chain(&self) -> Option<&'static str> {
        self.chain
    }

    /// The subject with an offered change made; None where a view makes it, or the rule offers
    /// none.
    pub fn applied(&self, subject: &S::Subject, fix: &S::Fix) -> Option<S::Subject> {
        let apply = self.fixes.as_ref()?.apply?;
        Some(apply(subject, fix))
    }

    /// How a project reports the rule, and its limit: as the project sets a configurable rule,
    /// else as the rule says.
    pub fn setting(&self, settings: &RuleSettings) -> (RuleSeverity, f64) {
        let setting = if self.configurable { settings.get(self.id) } else { None };
        let severity = setting.map_or(self.severity, |setting| setting.severity);
        let limit = self
            .limit
            .map_or(0.0, |limit| setting.and_then(|setting| setting.limit).unwrap_or(limit.default));
        (severity, limit)
    }
}

/// A rule's failure in a run, with the rule, for views to explain and fix.
pub struct RuleResult<'r, 's, S: RuleStage> {
    pub rule: &'r Rule<S>,
    pub failure: RuleFailure<'s, S::Subject>,
}

impl<S: RuleStage> RuleResult<'_, '_, S> {
    pub fn explain(&self) -> RuleText<S::Details> {
        (self.rule.explain)(&self.failure)
    }
}

/// A rule's failure as views read it: which rule, how it is reported, what it says (with what its
/// stage adds, such as what it is about), how many subjects or lines break it and which, and every
/// fix its rule offers. It names no rule: a view finds the rule by its id.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding<F, D> {
    pub rule: &'static str,
    pub severity: ReportedSeverity,
    pub text: RuleText<D>,
    /// How many lines break it; for a rule without lines, how many subjects.
    pub count: u64,
    /// The lines that break it, consecutive ones merged; empty for a rule without lines.
    pub lines: Vec<RuleLines>,
    /// What its rule offers for it, the suggested change first.
    pub fixes: Vec<F>,
}

impl<S: RuleStage> RuleResult<'_, '_, S> {
    /// The failure as views read it.
    pub fn finding(&self) -> Finding<S::Fix, S::Details> {
        Finding {
            rule: self.rule.id,
            severity: self.failure.severity,
            text: self.explain(),
            count: self.failure.count,
            lines: self.failure.lines.clone(),
            fixes: self.rule.fixes.as_ref().map(|fixes| (fixes.offer)(&self.failure)).unwrap_or_default(),
        }
    }
}

/// Which rules a run tests, and how it groups their failures.
pub struct RuleRun<'a, T> {
    pub settings: Option<&'a RuleSettings>,
    /// Only the rules reported at this severity or above; Error for the rules that block.
    pub level: ReportedSeverity,
    /// The group a subject's failures are reported in: one failure per rule and group. Without,
    /// each subject fails on its own.
    pub group: Option<&'a dyn Fn(&T) -> String>,
}

impl<T> Default for RuleRun<'_, T> {
    fn default() -> Self {
        Self { settings: None, level: ReportedSeverity::Warning, group: None }
    }
}

/// Where a failure is kept: its rule, and its subject's group or, without groups, its subject.
#[derive(PartialEq, Eq, Hash)]
enum FailureKey {
    Group(&'static str, String),
    Subject(&'static str, usize),
}

/// A failure as a run records it, with how far its worst subject breaks the rule.
struct Recorded<'r, 's, S: RuleStage> {
    rule: &'r Rule<S>,
    failure: RuleFailure<'s, S::Subject>,
    /// What `measure` gives for `worst`; -Infinity until it has measured one.
    furthest: f64,
}

impl<'s, S: RuleStage> Recorded<'_, 's, S> {
    /// Adds a failing subject to its rule's failure: its worst so far, its lines, its count.
    fn record(&mut self, subject: &'s S::Subject) {
        let failure = &mut self.failure;
        if let Some(measure) = self.rule.measure {
            let value = measure(subject);
            if value > self.furthest {
                self.furthest = value;
                failure.worst = subject;
            }
        }
        let Some(locate) = self.rule.locate else {
            failure.count += 1;
            return;
        };
        for line in locate(subject) {
            match failure.lines.last_mut() {
                Some(last) if line <= last.end => continue,
                Some(last) if line == last.end + 1 => last.end = line,
                _ => failure.lines.push(RuleLines { start: line, end: line }),
            }
            failure.count += 1;
        }
    }
}

/// Tests subjects against one stage's rules, as `run` scopes them: the failures, in the order
/// subjects first fail them.
pub fn run_rules<'r, 's, S: RuleStage>(
    rules: &'r [Rule<S>],
    subjects: impl IntoIterator<Item = &'s S::Subject>,
    run: &RuleRun<'_, S::Subject>,
) -> Vec<RuleResult<'r, 's, S>>
where
    S::Subject: 's,
{
    let empty = RuleSettings::new();
    let settings = run.settings.unwrap_or(&empty);
    let level = RuleSeverity::from(run.level).rank();
    let tested: Vec<(&Rule<S>, ReportedSeverity, f64)> = rules
        .iter()
        .filter_map(|rule| {
            let (severity, limit) = rule.setting(settings);
            let reported = severity.reported()?;
            (severity.rank() >= level).then_some((rule, reported, limit))
        })
        .collect();
    let mut recorded: Vec<Recorded<'r, 's, S>> = vec![];
    let mut index_of: HashMap<FailureKey, usize> = HashMap::new();
    for (index, subject) in subjects.into_iter().enumerate() {
        let name = run.group.map(|group| group(subject));
        let mut failed_chains: Vec<&str> = vec![];
        for &(rule, severity, limit) in &tested {
            if rule.chain.is_some_and(|chain| failed_chains.contains(&chain)) {
                continue;
            }
            if (rule.test)(subject, limit) {
                continue;
            }
            if let Some(chain) = rule.chain {
                failed_chains.push(chain);
            }
            let key = match &name {
                Some(name) => FailureKey::Group(rule.id, name.clone()),
                None => FailureKey::Subject(rule.id, index),
            };
            let at = *index_of.entry(key).or_insert_with(|| {
                recorded.push(Recorded {
                    rule,
                    failure: RuleFailure {
                        severity,
                        limit,
                        group: name.clone(),
                        first: subject,
                        worst: subject,
                        count: 0,
                        lines: vec![],
                    },
                    furthest: f64::NEG_INFINITY,
                });
                recorded.len() - 1
            });
            if let Some(failure) = recorded.get_mut(at) {
                failure.record(subject);
            }
        }
    }
    recorded.into_iter().map(|Recorded { rule, failure, .. }| RuleResult { rule, failure }).collect()
}
