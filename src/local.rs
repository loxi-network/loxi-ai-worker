//! Local-only B2 boundary. No Grid assignment, lease, listener or runtime
//! implementation. All adapters are privileged, mandatory and independently
//! authenticated; a valid shape is not evidence.
use crate::{
    ai, core as c, decode_inference, encode_inference, DecodedText, Error, InferenceRequest,
    InputBundle, ModelBinding, ModelEvidence, Result, RuntimeKind, MAX_RUNTIME_FRAME,
};
use serde::{
    de::{self, value::MapAccessDeserializer, IgnoredAny, MapAccess, Visitor},
    Deserialize, Deserializer,
};

// B2 accepts only a complete, object-shaped llama.cpp terminal. Keep the
// approved shared codec responsible for actual text/model/usage semantics.
// Inspect the original bytes, not a Value/map roundtrip that could collapse
// duplicate fields. Restrict serde's struct decoding to JSON objects (it
// otherwise accepts positional sequences too).
struct TerminalObject<T>(T);
impl<'de, T: Deserialize<'de>> Deserialize<'de> for TerminalObject<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct ObjectVisitor<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
            type Value = TerminalObject<T>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a terminal JSON object")
            }
            fn visit_map<M: MapAccess<'de>>(
                self,
                map: M,
            ) -> std::result::Result<Self::Value, M::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(TerminalObject)
            }
        }
        d.deserialize_map(ObjectVisitor(std::marker::PhantomData))
    }
}

// Declare the existing codec's relevant fields for duplicate detection,
// without interpreting them twice. Unknown provider metadata is ignored.
#[derive(Deserialize)]
struct TerminalEnvelope {
    object: String,
    choices: Vec<TerminalObject<TerminalChoice>>,
    #[serde(rename = "id")]
    _id: IgnoredAny,
    #[serde(rename = "model")]
    _model: IgnoredAny,
    #[serde(rename = "usage")]
    _usage: TerminalObject<TerminalUsage>,
    #[serde(default, rename = "error")]
    _error: IgnoredAny,
}
#[derive(Deserialize)]
struct TerminalChoice {
    #[serde(rename = "index")]
    _index: IgnoredAny,
    #[serde(rename = "finish_reason")]
    _finish_reason: IgnoredAny,
    #[serde(rename = "message")]
    _message: TerminalObject<TerminalMessage>,
    #[serde(default, rename = "delta", deserialize_with = "reject_delta")]
    _delta: (),
}
fn reject_delta<'de, D: Deserializer<'de>>(_: D) -> std::result::Result<(), D::Error> {
    Err(de::Error::custom("fragment field in terminal"))
}
#[derive(Deserialize)]
struct TerminalMessage {
    #[serde(rename = "role")]
    _role: IgnoredAny,
    #[serde(rename = "content")]
    _content: IgnoredAny,
    #[serde(default, rename = "tool_calls")]
    _tool_calls: IgnoredAny,
    #[serde(default, rename = "function_call")]
    _function_call: IgnoredAny,
    #[serde(default, rename = "thinking")]
    _thinking: IgnoredAny,
    // JSON unit accepts explicit null only. A non-null refusal never
    // becomes a successful result; duplicate null keys are still rejected.
    #[serde(default, rename = "refusal")]
    _refusal: (),
}
#[derive(Deserialize)]
struct TerminalUsage {
    #[serde(rename = "prompt_tokens")]
    _prompt_tokens: IgnoredAny,
    #[serde(rename = "completion_tokens")]
    _completion_tokens: IgnoredAny,
}
fn validate_terminal_envelope(raw: &[u8]) -> Result<()> {
    if raw.is_empty() || raw.len() > MAX_RUNTIME_FRAME {
        return Err(Error::Limit);
    }
    let TerminalObject(envelope): TerminalObject<TerminalEnvelope> =
        serde_json::from_slice(raw).map_err(|_| Error::Invalid)?;
    // Unlike the Principal provider seam, the approved runtime codec
    // requires the discriminator. Absence is not a compatible completion.
    if envelope.object != "chat.completion" || envelope.choices.len() != 1 {
        return Err(Error::Invalid);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub utc_ms: u64,
    pub monotonic_ms: u64,
}
impl Clock {
    fn after(self, earlier: Self) -> bool {
        self.utc_ms >= earlier.utc_ms && self.monotonic_ms >= earlier.monotonic_ms
    }
}

/// Private exact Coordinator selection and effect identity. TaskRequest
/// carries its canonical owner, requirements, parameters and input refs.
/// The host authenticates these fields, not a model or page supplied DTO.
#[derive(Clone, PartialEq, Eq)]
pub struct Selection {
    pub slot: c::Digest,
    pub invocation: c::Digest,
    pub mission: String,
    pub session: c::Digest,
    pub task_id: String,
    pub effect_sequence: u32,
    pub local_alias: String,
    pub task: c::TaskRequest,
    pub deadline_ms: u64,
    pub monotonic_deadline_ms: u64,
}
fn nonzero(d: c::Digest) -> bool {
    d.0 != [0; 32]
}
fn token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
}
impl Selection {
    fn validate(&self, model: &LocalModel) -> Result<()> {
        self.task.validate()?;
        if !nonzero(self.slot)
            || !nonzero(self.invocation)
            || !nonzero(self.session)
            || !token(&self.mission)
            || !token(&self.task_id)
            || !token(&self.local_alias)
            || self.effect_sequence == 0
            || self.monotonic_deadline_ms == 0
            || self.deadline_ms > self.task.requirement.window.expires_ms
            || self.deadline_ms <= self.task.requirement.window.issued_ms
            || self.task.requirement.profile != model.binding.reference()?
            || self.task.requirement.operation != ai::Operation::Llm.qualified()
            || self.task.requirement.policy.retry != c::RetryPolicy::Never
            || self.task.requirement.policy.payment != c::PaymentPolicy::FreeOnly
        {
            return Err(Error::Correlation);
        }
        Ok(())
    }
    fn live(&self, now: Clock, earlier: Clock) -> Result<()> {
        if !now.after(earlier)
            || now.utc_ms < self.task.requirement.window.issued_ms
            || now.utc_ms >= self.deadline_ms
            || now.monotonic_ms >= self.monotonic_deadline_ms
        {
            return Err(Error::Stale);
        }
        Ok(())
    }
}

/// Immutable private provisioned tokenizer/template/config commitment.
/// Not a new public profile dimension or hardware attestation.
#[derive(Clone)]
pub struct LocalModel {
    binding: ModelBinding,
    tokenizer: c::Digest,
}
impl LocalModel {
    pub fn new(binding: ModelBinding, tokenizer: c::Digest) -> Result<Self> {
        if binding.runtime() != RuntimeKind::LlamaCpp || !nonzero(tokenizer) {
            return Err(Error::Unsupported);
        }
        Ok(Self { binding, tokenizer })
    }
    pub fn binding(&self) -> &ModelBinding {
        &self.binding
    }
    pub fn tokenizer(&self) -> c::Digest {
        self.tokenizer
    }
    fn verify(&self, evidence: LocalModelEvidence) -> Result<()> {
        self.binding.bind_evidence(&evidence.model)?;
        if evidence.tokenizer != self.tokenizer {
            return Err(Error::Correlation);
        }
        Ok(())
    }
}
pub struct LocalModelEvidence {
    pub model: ModelEvidence,
    pub tokenizer: c::Digest,
}
pub struct TokenEvidence {
    pub tokenizer: c::Digest,
    pub request_digest: c::Digest,
    pub prompt_tokens: u64,
}

/// Durable private intent, bound to exact canonical task, actual model
/// evidence and tokenizer count of the exact prepared runtime input.
#[derive(Clone, PartialEq, Eq)]
pub struct Intent {
    pub selection: Selection,
    pub identity: c::ProfileIdentity,
    pub runtime_fingerprint: c::Digest,
    pub tokenizer: c::Digest,
    pub task_digest: c::Digest,
    pub request_digest: c::Digest,
    pub prompt_tokens: u64,
    pub prepared_at: Clock,
}
#[derive(Clone, PartialEq, Eq)]
pub struct Handoff {
    pub invocation: c::Digest,
    pub slot: c::Digest,
    pub task_digest: c::Digest,
    pub request_digest: c::Digest,
    /// Authenticated original supervisor/process binding, not PID.
    pub process_binding: c::Digest,
}
impl Handoff {
    fn bind(&self, intent: &Intent) -> Result<()> {
        if self.invocation != intent.selection.invocation
            || self.slot != intent.selection.slot
            || self.task_digest != intent.task_digest
            || self.request_digest != intent.request_digest
            || !nonzero(self.process_binding)
        {
            return Err(Error::Correlation);
        }
        Ok(())
    }
}
pub struct Launch<'a> {
    pub intent: &'a Intent,
    pub model: &'a LocalModel,
    pub inference: &'a InferenceRequest,
    pub edge: Clock,
}
/// Complete authenticated original no-listener response. The existing
/// llama.cpp codec is reused as a private bounded record shape, not HTTP.
pub struct Terminal {
    pub handoff: Handoff,
    pub response: Vec<u8>,
    pub started: Clock,
    pub ended: Clock,
}
pub trait Runtime {
    /// Inspect actual pinned local artifact, executable/libs/config/template,
    /// no pull, no listener, no loading or inference during inspection.
    fn verify_model(&mut self, model: &LocalModel) -> Result<LocalModelEvidence>;
    /// One immediate bounded nonblocking handoff at the physical edge.
    /// Revalidate live permission, clocks, exact bytes and slot; persist
    /// original process/device custody before it can execute. No buffered
    /// permit, arbitrary CLI args, retry, replacement or implicit egress.
    fn launch(&mut self, launch: Launch<'_>) -> Result<Handoff>;
    /// Explicit one-time authenticated read of complete original terminal;
    /// no read/exit/EOF is not proof of stop. None is unresolved in B2.
    fn terminal(
        &mut self,
        intent: &Intent,
        handoff: &Handoff,
        max_bytes: usize,
    ) -> Result<Option<Terminal>>;
    /// Signal only original durable invocation, including ambiguous handoff.
    /// No PID guessing, no inference of stop from return/timeout/absence.
    fn cancel(&mut self, intent: &Intent, handoff: Option<&Handoff>) -> Result<()>;
}
pub struct UnavailableRuntime;
impl Runtime for UnavailableRuntime {
    fn verify_model(&mut self, _: &LocalModel) -> Result<LocalModelEvidence> {
        Err(Error::Unsupported)
    }
    fn launch(&mut self, _: Launch<'_>) -> Result<Handoff> {
        Err(Error::Unsupported)
    }
    fn terminal(&mut self, _: &Intent, _: &Handoff, _: usize) -> Result<Option<Terminal>> {
        Err(Error::Unsupported)
    }
    fn cancel(&mut self, _: &Intent, _: Option<&Handoff>) -> Result<()> {
        Err(Error::Unsupported)
    }
}

/// Independent positive original physical stop evidence. A digest is only
/// a binding to authenticated external evidence, not proof by itself.
#[derive(Clone, PartialEq, Eq)]
pub struct StopProof {
    pub handoff: Handoff,
    pub terminal_digest: c::Digest,
    pub evidence: c::Digest,
}
pub trait StopAuthority {
    /// Independently prove original invocation and all descendants, device
    /// work and outstanding side effects have ceased; no process-exit
    /// shortcut, no inference from successful logical output.
    fn stopped(
        &mut self,
        intent: &Intent,
        handoff: &Handoff,
        terminal_digest: c::Digest,
    ) -> Result<StopProof>;
    /// Independently authenticate the exact original stop and the actual
    /// durable authorized storage disposition, including exact readback.
    fn verify_disposition(
        &mut self,
        intent: &Intent,
        plan: &StagePlan,
        readback: &StageReadback,
    ) -> Result<DispositionProof>;
}

#[derive(Clone, PartialEq, Eq)]
pub struct DispositionProof {
    pub stop: StopProof,
    pub output_ref: c::PayloadRef,
    pub report_ref: c::PayloadRef,
    /// Independent authenticated binding of stop AND durable disposition.
    pub evidence: c::Digest,
}

#[derive(Clone, PartialEq, Eq)]
pub struct StagePlan {
    pub stop: StopProof,
    pub report: ai::ResultReport,
    pub report_ref: c::PayloadRef,
    pub prompt_tokens: u64,
    pub output_tokens: u64,
    pub ended: Clock,
}
pub struct StageReadback {
    pub handoff: Handoff,
    pub output_ref: c::PayloadRef,
    pub output: Vec<u8>,
    pub report_ref: c::PayloadRef,
    pub report_frame: Vec<u8>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Issued,
    Running,
    Collecting,
    Staging,
    CancelIssued,
    Finished,
}
/// Private durable record; no canonical wire changes. All transitions
/// retain intent, original handoff and any possibly staged disposition.
#[derive(Clone, PartialEq, Eq)]
pub struct Record {
    pub revision: u64,
    pub intent: Intent,
    pub phase: Phase,
    pub handoff: Option<Handoff>,
    pub stage: Option<StagePlan>,
    pub disposition: Option<DispositionProof>,
}

/// Independent authenticated physical slot custody, durable across crash.
/// The actual implementation must share one physical resource boundary
/// with distributed workers/all aliases, reject any duplicate invocation
/// OR same original task (even a new invocation/alias), and distinguish
/// virgin from lost/rolled-back state. Claim and CAS durably commit and
/// read back the exact record. with_current serializes and verifies the
/// same commitment before AND after the callback; no cached permits.
/// B2 has no reset/release/recovery/reopen path, even for Finished. An
/// ambiguous claim/CAS or effect must retain slot and tombstone until an
/// independent later recovery/release protocol proves disposition.
pub trait Custody {
    fn claim(&mut self, record: &Record) -> Result<()>;
    fn replace(&mut self, expected: &Record, next: &Record) -> Result<()>;
    fn with_current(
        &mut self,
        record: &Record,
        operation: impl FnOnce() -> Result<()>,
    ) -> Result<()>;
}
pub trait StartAccess {
    fn now(&mut self) -> Result<Clock>;
    /// Authenticate live scope, input consent and exact ordered refs before
    /// any read. Enforce limits at ingress, including parameter bytes.
    fn inputs(&mut self, selection: &Selection) -> Result<InputBundle>;
    /// Independently tokenize actual template + exact prepared bytes and
    /// check privacy, quota and immutable profile. No byte-based estimates.
    fn tokenize(
        &mut self,
        selection: &Selection,
        model: &LocalModel,
        bundle: &InputBundle,
        inference: &InferenceRequest,
    ) -> Result<TokenEvidence>;
    /// Revalidate live edge, including original consent, clock, custody,
    /// model, actual tokenizer, privacy, resources and cancel/revoke.
    fn authorize_launch(&mut self, intent: &Intent) -> Result<Clock>;
}
pub trait CollectAccess {
    fn now(&mut self) -> Result<Clock>;
    /// Independently authenticate actual original complete drained response
    /// and usage counters, exact model/tokenizer/process and disclosure.
    fn authenticate_terminal(&mut self, intent: &Intent, terminal: &Terminal) -> Result<()>;
    fn authorize_output(&mut self, intent: &Intent, text: &DecodedText) -> Result<c::PayloadRef>;
    fn authorize_report(
        &mut self,
        intent: &Intent,
        report: &ai::ResultReport,
    ) -> Result<c::PayloadRef>;
}
pub trait StageAccess {
    /// Recheck current authorization, exact bytes/refs, private custody and
    /// both deadlines at atomic stage of output AND canonical report.
    /// Return authenticated durable readback of exact original transaction,
    /// not an echo of the arguments or success from a missing entry.
    fn stage(&mut self, record: &Record, output: &[u8], report: &[u8]) -> Result<StageReadback>;
    /// Live post-stage disclosure authority for this exact disposition.
    fn authorize_result(&mut self, record: &Record, readback: &StageReadback) -> Result<Clock>;
    fn now(&mut self) -> Result<Clock>;
}
pub struct ControlAuthorization {
    pub now: Clock,
    pub expires: Clock,
}
/// Separate current control authority; execution expiry never authorizes
/// a signal and never blocks a separately authorized original signal.
pub trait Authority {
    fn with_start(
        &mut self,
        selection: &Selection,
        model: &LocalModel,
        operation: impl FnOnce(&mut dyn StartAccess) -> Result<()>,
    ) -> Result<()>;
    fn with_collect(
        &mut self,
        record: &Record,
        operation: impl FnOnce(&mut dyn CollectAccess) -> Result<()>,
    ) -> Result<()>;
    fn with_stage(
        &mut self,
        record: &Record,
        operation: impl FnOnce(&mut dyn StageAccess) -> Result<()>,
    ) -> Result<()>;
    /// Fresh exact terminal disclosure gate after the durable Finished CAS.
    fn with_disclosure(
        &mut self,
        record: &Record,
        operation: impl FnOnce(Clock) -> Result<()>,
    ) -> Result<()>;
    fn with_control(
        &mut self,
        record: &Record,
        operation: impl FnOnce(ControlAuthorization) -> Result<()>,
    ) -> Result<()>;
}
/// Exact local terminal candidate for later Coordinator composition. No
/// lease, ACK, settlement receipt or authority from the result shape.
pub struct LocalStopped {
    pub selection: Selection,
    pub handoff: Handoff,
    pub evidence: c::Digest,
    pub report: ai::ResultReport,
    pub report_ref: c::PayloadRef,
}
fn capture<T>(out: &mut Option<Result<T>>, result: Result<T>) -> Result<()> {
    let status = result.as_ref().map(|_| ()).map_err(|e| *e);
    *out = Some(result);
    status
}
fn captured<T>(out: Option<Result<T>>) -> Result<T> {
    out.ok_or(Error::Uncertain)?
}
fn observe(last: &mut Option<Clock>, now: Clock) -> Result<Clock> {
    if last.is_some_and(|old| !now.after(old)) {
        return Err(Error::Stale);
    }
    *last = Some(now);
    Ok(now)
}
fn guarded<C: Custody, T>(
    custody: &mut C,
    record: &Record,
    op: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let mut out = None;
    custody.with_current(record, || capture(&mut out, op()))?;
    captured(out)
}

/// Single-use driver. No public runtime executor or detached authorization.
/// An attempted operation is closed before invoking privileged code; errors
/// or panic never reopen it. The independent custody record survives loss
/// of this in-memory instance; no recovery constructor or new launch from it.
pub struct LocalWorker<C, A, R, S> {
    custody: C,
    authority: A,
    runtime: R,
    stop: S,
    model: LocalModel,
    selection: Selection,
    attempted: bool,
    closed: bool,
    control_attempted: bool,
    record: Option<Record>,
    params: Option<ai::TaskParameters>,
    last_clock: Option<Clock>,
}
impl<C: Custody, A: Authority, R: Runtime, S: StopAuthority> LocalWorker<C, A, R, S> {
    pub fn new(
        custody: C,
        authority: A,
        runtime: R,
        stop: S,
        model: LocalModel,
        selection: Selection,
    ) -> Result<Self> {
        selection.validate(&model)?;
        Ok(Self {
            custody,
            authority,
            runtime,
            stop,
            model,
            selection,
            attempted: false,
            closed: false,
            control_attempted: false,
            record: None,
            params: None,
            last_clock: None,
        })
    }
    pub fn start(&mut self) -> Result<Handoff> {
        if self.attempted {
            return Err(Error::Conflict);
        }
        self.attempted = true;
        self.closed = true;
        let mut out = None;
        let selection = &self.selection;
        let model = &self.model;
        let custody = &mut self.custody;
        let runtime = &mut self.runtime;
        let record = &mut self.record;
        let params = &mut self.params;
        let last = &mut self.last_clock;
        self.authority.with_start(selection, model, |access| {
            capture(
                &mut out,
                (|| {
                    let now = observe(last, access.now()?)?;
                    selection.live(now, now)?;
                    model.verify(runtime.verify_model(model)?)?;
                    let bundle = access.inputs(selection)?;
                    let (parameters, inference) =
                        encode_inference(&model.binding, &selection.task, &bundle)?;
                    let tokens = access.tokenize(selection, model, &bundle, &inference)?;
                    let digest = ai::content_digest(inference.body());
                    let ai::Parameters::Llm { max_output_tokens } = parameters.parameters else {
                        return Err(Error::Unsupported);
                    };
                    if tokens.tokenizer != model.tokenizer
                        || tokens.request_digest != digest
                        || tokens.prompt_tokens == 0
                        || tokens
                            .prompt_tokens
                            .checked_add(u64::from(max_output_tokens))
                            .ok_or(Error::Limit)?
                            > model.binding.context_tokens()
                    {
                        return Err(Error::Correlation);
                    }
                    let prepared = observe(last, access.now()?)?;
                    selection.live(prepared, now)?;
                    let max = selection.task.requirement.policy.max_runtime_ms;
                    if selection.deadline_ms - prepared.utc_ms > max
                        || selection.monotonic_deadline_ms - prepared.monotonic_ms > max
                    {
                        return Err(Error::Correlation);
                    }
                    let intent = Intent {
                        selection: selection.clone(),
                        identity: model.binding.descriptor().identity()?,
                        runtime_fingerprint: model.binding.runtime_fingerprint(),
                        tokenizer: model.tokenizer,
                        task_digest: c::digest(&selection.task)?,
                        request_digest: digest,
                        prompt_tokens: tokens.prompt_tokens,
                        prepared_at: prepared,
                    };
                    let issued = Record {
                        revision: 1,
                        intent,
                        phase: Phase::Issued,
                        handoff: None,
                        stage: None,
                        disposition: None,
                    };
                    // The instance is already closed. An ambiguous/denied
                    // claim cannot be adopted as this instance's control right.
                    custody.claim(&issued)?;
                    *record = Some(issued.clone());
                    let handoff = guarded(custody, &issued, || {
                        model.verify(runtime.verify_model(model)?)?;
                        let edge = observe(last, access.authorize_launch(&issued.intent)?)?;
                        selection.live(edge, prepared)?;
                        let handoff = runtime.launch(Launch {
                            intent: &issued.intent,
                            model,
                            inference: &inference,
                            edge,
                        })?;
                        handoff.bind(&issued.intent)?;
                        Ok(handoff)
                    })?;
                    *params = Some(parameters);
                    Ok(handoff)
                })(),
            )
        })?;
        let handoff = captured(out)?;
        let mut next = self.record.clone().ok_or(Error::Uncertain)?;
        next.phase = Phase::Running;
        next.handoff = Some(handoff.clone());
        self.transition(next)?;
        self.closed = false;
        Ok(handoff)
    }
    fn transition(&mut self, mut next: Record) -> Result<()> {
        let previous = self.record.as_ref().ok_or(Error::Missing)?;
        next.revision = previous.revision.checked_add(1).ok_or(Error::Limit)?;
        self.custody.replace(previous, &next)?;
        // Even a lost CAS response cannot yield an accepted result or a
        // fresh slot. Exact durable current readback is mandatory.
        guarded(&mut self.custody, &next, || Ok(()))?;
        self.record = Some(next);
        Ok(())
    }
    pub fn collect(&mut self) -> Result<LocalStopped> {
        if self.closed {
            return Err(Error::Uncertain);
        }
        self.closed = true;
        let mut next = self.record.clone().ok_or(Error::Missing)?;
        if next.phase != Phase::Running {
            return Err(Error::Conflict);
        }
        next.phase = Phase::Collecting;
        self.transition(next)?;
        let record = self.record.as_ref().ok_or(Error::Missing)?;
        let intent = &record.intent;
        let handoff = record.handoff.as_ref().ok_or(Error::Correlation)?;
        let params = self.params.as_ref().ok_or(Error::Missing)?;
        let last = self.last_clock.ok_or(Error::Missing)?;
        let mut out = None;
        let model = &self.model;
        let runtime = &mut self.runtime;
        let stop = &mut self.stop;
        let authority = &mut self.authority;
        let clock = &mut self.last_clock;
        let (plan, output, frame, observed) = guarded(&mut self.custody, record, || {
            authority.with_collect(record, |access| {
                capture(
                    &mut out,
                    (|| {
                        let now = observe(clock, access.now()?)?;
                        intent.selection.live(now, last)?;
                        model.verify(runtime.verify_model(model)?)?;
                        let terminal = runtime
                            .terminal(intent, handoff, MAX_RUNTIME_FRAME)?
                            .ok_or(Error::Uncertain)?;
                        if terminal.handoff != *handoff
                            || terminal.response.is_empty()
                            || terminal.response.len() > MAX_RUNTIME_FRAME
                            || !terminal.started.after(last)
                            || !terminal.ended.after(terminal.started)
                            || !now.after(terminal.ended)
                        {
                            return Err(Error::Correlation);
                        }
                        intent.selection.live(terminal.ended, last)?;
                        access.authenticate_terminal(intent, &terminal)?;
                        model.verify(runtime.verify_model(model)?)?;
                        validate_terminal_envelope(&terminal.response)?;
                        let text = decode_inference(&model.binding, params, &terminal.response)?;
                        if text.prompt_tokens() != intent.prompt_tokens {
                            return Err(Error::Correlation);
                        }
                        let ai::Parameters::Llm { max_output_tokens } = params.parameters else {
                            return Err(Error::Unsupported);
                        };
                        if text.status() == ai::ResultStatus::Partial
                            && text.output_tokens() != u64::from(max_output_tokens)
                        {
                            return Err(Error::Correlation);
                        }
                        let digest = ai::content_digest(&terminal.response);
                        let proof = stop.stopped(intent, handoff, digest)?;
                        if proof.handoff != *handoff
                            || proof.terminal_digest != digest
                            || !nonzero(proof.evidence)
                        {
                            return Err(Error::Correlation);
                        }
                        let reference = access.authorize_output(intent, &text)?;
                        params.validate_new_output_at(
                            &intent.selection.task,
                            model.binding.descriptor(),
                            0,
                            &reference,
                        )?;
                        let output = ai::ResultOutput {
                            kind: ai::OutputKind::Text,
                            payload: reference,
                        };
                        output.verify_bytes(text.text().as_bytes())?;
                        let report = ai::ResultReport {
                            key: intent.selection.task.key.clone(),
                            request_digest: intent.selection.task.semantic_digest()?,
                            profile: intent.selection.task.requirement.profile.clone(),
                            operation: ai::Operation::Llm,
                            status: text.status(),
                            outputs: ai::List(vec![output]),
                            error: None,
                        };
                        report.bind(&intent.selection.task, model.binding.descriptor(), params)?;
                        let frame = ai::encode(&report)?;
                        let report_ref = access.authorize_report(intent, &report)?;
                        if report_ref != report.reference(report_ref.id)?
                            || report_ref.id == report.outputs.0[0].payload.id
                            || intent
                                .selection
                                .task
                                .requirement
                                .parameters
                                .iter()
                                .chain(&intent.selection.task.requirement.inputs.0)
                                .any(|r| r.id == report_ref.id)
                        {
                            return Err(Error::Correlation);
                        }
                        let observed = observe(clock, access.now()?)?;
                        intent.selection.live(observed, now)?;
                        let plan = StagePlan {
                            stop: proof,
                            report,
                            report_ref,
                            prompt_tokens: text.prompt_tokens(),
                            output_tokens: text.output_tokens(),
                            ended: terminal.ended,
                        };
                        Ok((plan, text.text().as_bytes().to_vec(), frame, observed))
                    })(),
                )
            })?;
            captured(out)
        })?;
        self.last_clock = Some(observed);
        let mut next = self.record.clone().ok_or(Error::Missing)?;
        next.phase = Phase::Staging;
        next.stage = Some(plan.clone());
        self.transition(next)?;
        let record = self.record.as_ref().ok_or(Error::Missing)?;
        let authority = &mut self.authority;
        let stop = &mut self.stop;
        let clock = &mut self.last_clock;
        let mut out = None;
        let (final_clock, disposition) = guarded(&mut self.custody, record, || {
            authority.with_stage(record, |access| {
                capture(
                    &mut out,
                    (|| {
                        let now = observe(clock, access.now()?)?;
                        record.intent.selection.live(now, observed)?;
                        let readback = access.stage(record, &output, &frame)?;
                        if readback.handoff != plan.stop.handoff
                            || readback.output_ref != plan.report.outputs.0[0].payload
                            || readback.report_ref != plan.report_ref
                            || readback.output != output
                            || readback.report_frame != frame
                        {
                            return Err(Error::Correlation);
                        }
                        plan.report.outputs.0[0].verify_bytes(&readback.output)?;
                        if ai::decode::<ai::ResultReport>(&readback.report_frame)? != plan.report {
                            return Err(Error::Correlation);
                        }
                        let disposition =
                            stop.verify_disposition(&record.intent, &plan, &readback)?;
                        if disposition.stop != plan.stop
                            || disposition.output_ref != readback.output_ref
                            || disposition.report_ref != readback.report_ref
                            || !nonzero(disposition.evidence)
                        {
                            return Err(Error::Correlation);
                        }
                        let final_clock =
                            observe(clock, access.authorize_result(record, &readback)?)?;
                        record.intent.selection.live(final_clock, now)?;
                        Ok((final_clock, disposition))
                    })(),
                )
            })?;
            captured(out)
        })?;
        self.last_clock = Some(final_clock);
        let mut next = self.record.clone().ok_or(Error::Missing)?;
        next.phase = Phase::Finished;
        next.disposition = Some(disposition.clone());
        self.transition(next)?;
        let record = self.record.as_ref().ok_or(Error::Missing)?;
        let clock = &mut self.last_clock;
        let mut out = None;
        let authority = &mut self.authority;
        guarded(&mut self.custody, record, || {
            authority.with_disclosure(record, |now| {
                capture(
                    &mut out,
                    (|| {
                        let now = observe(clock, now)?;
                        record.intent.selection.live(now, final_clock)
                    })(),
                )
            })?;
            captured(out)
        })?;
        Ok(LocalStopped {
            selection: self.selection.clone(),
            handoff: plan.stop.handoff,
            evidence: disposition.evidence,
            report: plan.report,
            report_ref: plan.report_ref,
        })
    }
    /// One separately authorized control signal, including after expiry or
    /// uncertain launch/read/stage. Never frees the slot or creates a result.
    pub fn cancel(&mut self) -> Result<()> {
        if self.control_attempted {
            return Err(Error::Conflict);
        }
        let mut next = self.record.clone().ok_or(Error::Missing)?;
        if next.phase == Phase::Finished {
            return Err(Error::Conflict);
        }
        self.control_attempted = true;
        self.closed = true;
        next.phase = Phase::CancelIssued;
        self.transition(next)?;
        let record = self.record.as_ref().ok_or(Error::Missing)?;
        let last = self.last_clock.ok_or(Error::Missing)?;
        let mut out = None;
        let authority = &mut self.authority;
        let runtime = &mut self.runtime;
        let clock = &mut self.last_clock;
        guarded(&mut self.custody, record, || {
            authority.with_control(record, |grant| {
                capture(
                    &mut out,
                    (|| {
                        observe(clock, grant.now)?;
                        if !grant.now.after(last)
                            || grant.now.utc_ms >= grant.expires.utc_ms
                            || grant.now.monotonic_ms >= grant.expires.monotonic_ms
                        {
                            return Err(Error::Stale);
                        }
                        runtime.cancel(&record.intent, record.handoff.as_ref())
                    })(),
                )
            })?;
            captured(out)
        })
    }
}
