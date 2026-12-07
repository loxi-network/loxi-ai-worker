use crate::{
    ai, core as c, decode_inference, encode_inference, sdk, DecodedText, Error, InferenceRequest,
    InputBundle, ModelBinding, ModelEvidence, Result, RuntimeKind,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

const MAX_MODELS_PER_WORKER: usize = 64;
const MAX_ATTEMPTS: usize = 4096;

/// Immutable exact private runtime invocation. Only the trusted local runtime
/// supervisor sees the correlation; the inference body never contains it.
pub struct Launch<'a> {
    pub model: &'a ModelBinding,
    pub correlation: &'a c::LeaseCorrelation,
    pub resources: &'a c::ResourceClaim,
    pub inference: &'a InferenceRequest,
    pub deadline_ms: u64,
    pub monotonic_deadline_ms: u64,
}

/// Observed response of the exact original invocation. This is not an ACK.
/// A host may supply it only after authenticating the originating process/
/// socket and fully draining the response. Timings are host observations,
/// not a runtime's unauthenticated wall clock or guessed completion.
pub struct RuntimeTerminal {
    pub correlation: c::LeaseCorrelation,
    pub response: Vec<u8>,
    pub started_mono_ms: u64,
    pub ended_mono_ms: u64,
    pub ended_utc_ms: u64,
    pub first_text_mono_ms: Option<u64>,
}

/// Privileged native host adapter. No network addresses, executable paths,
/// arguments, model pulls or tool callbacks are supplied by Principal.
/// No permissive implementation: an absent adapter returns Unsupported.
/// The host must keep real custody of the pinned immutable model/runtime,
/// including executable + libraries, exact configured context, sandbox,
/// local-only transport, resources and descendants across process crashes.
pub trait RuntimeHost {
    /// Authenticate real descriptor/artifact/version/runtime/capabilities and
    /// exact installed (Ollama: already loaded local, noncloud) binding.
    /// Read-only; a declaration or an API's model string is not evidence.
    fn verify_model(&mut self, model: &ModelBinding) -> Result<ModelEvidence>;
    /// Immediate, bounded, nonblocking single start of the exact model/body.
    /// Recheck trusted UTC/monotonic deadline and all live conditions at
    /// actual launch under SDK and data gates. Do not buffer a permit or
    /// retry an uncertain send. No pull/load fallback, arbitrary tools,
    /// release or publication. Error may mean an effect escaped.
    fn launch(&mut self, launch: Launch<'_>) -> Result<()>;
    /// Signal the original durable process/session only. No PID/name guess,
    /// kill of another task or claim that cancellation physically stopped.
    fn cancel(&mut self, correlation: &c::LeaseCorrelation) -> Result<()>;
    /// Read the exact bounded terminal frame from the tracked invocation
    /// within the live output gate. No retry/launch, no raw errors or secrets.
    /// None is pending/unknown, never physical cessation.
    fn terminal(
        &mut self,
        correlation: &c::LeaseCorrelation,
        max_bytes: usize,
    ) -> Result<Option<RuntimeTerminal>>;
}
pub struct UnavailableRuntime;
impl RuntimeHost for UnavailableRuntime {
    fn verify_model(&mut self, _: &ModelBinding) -> Result<ModelEvidence> {
        Err(Error::Unsupported)
    }
    fn launch(&mut self, _: Launch<'_>) -> Result<()> {
        Err(Error::Unsupported)
    }
    fn cancel(&mut self, _: &c::LeaseCorrelation) -> Result<()> {
        Err(Error::Unsupported)
    }
    fn terminal(&mut self, _: &c::LeaseCorrelation, _: usize) -> Result<Option<RuntimeTerminal>> {
        Err(Error::Unsupported)
    }
}

/// Data plane trust boundary: the approved SDK data_access is structural
/// only and returns Unsupported. No provider or ticket issuer here.
/// A future host must obtain authenticated exact per-ref DataTickets,
/// real serialized live hold/intent, auth/revocation and data authorization;
/// never infer from Assignment, a cached grant or content hash. The scope
/// must cover read, content policy and the actual runtime launch callback.
pub struct AuthorizedInputs {
    pub bundle: InputBundle,
    pub policy: c::DomainPolicy,
    pub tickets: Vec<c::SignedDataTicket>,
}
fn bind_ticket(
    a: &sdk::Assignment<'_>,
    policy: &c::DomainPolicy,
    ticket: &c::SignedDataTicket,
    audience: c::ServiceId,
    direction: c::DataAccess,
    payload: &c::PayloadRef,
    now: u64,
    deadline: u64,
) -> Result<()> {
    ticket.validate()?;
    ticket.body.bind(
        &a.admission.body,
        a.task,
        &a.grant.body,
        a.hold,
        policy,
        now,
    )?;
    if ticket.body.context.audience_id != audience
        || ticket.body.access != direction
        || ticket.body.payload != *payload
        || ticket.body.context.validity.expires_ms > deadline
        || ticket.body.context.validity.expires_ms > a.intent.dispatch_deadline_ms
    {
        return Err(Error::Correlation);
    }
    Ok(())
}
impl AuthorizedInputs {
    fn bind(
        &self,
        a: &sdk::Assignment<'_>,
        audience: c::ServiceId,
        now: u64,
        deadline: u64,
    ) -> Result<()> {
        let refs = a
            .task
            .requirement
            .parameters
            .iter()
            .chain(&a.task.requirement.inputs.0);
        if self.tickets.len() != refs.clone().count() || self.tickets.len() > 9 {
            return Err(Error::Correlation);
        }
        let mut ids = BTreeSet::new();
        for (ticket, payload) in self.tickets.iter().zip(refs) {
            if !ids.insert(ticket.body.ticket) {
                return Err(Error::Conflict);
            }
            bind_ticket(
                a,
                &self.policy,
                ticket,
                audience,
                c::DataAccess::Read,
                payload,
                now,
                deadline,
            )?;
        }
        Ok(())
    }
}
pub trait InputGate {
    fn with_inputs<T>(
        &mut self,
        assignment: &sdk::Assignment<'_>,
        execution: &sdk::Execution<'_>,
        model: &ModelBinding,
        operation: impl FnOnce(AuthorizedInputs, &mut dyn InputPolicy) -> Result<T>,
    ) -> Result<T>;
}
pub trait InputPolicy {
    /// Fresh trusted UTC/monotonic sample from the same clock basis as SDK.
    fn now(&mut self) -> Result<(u64, u64)>;
    /// Verify exact owned refs and their bytes, quota/MIME, credential guards
    /// on original/normalized and encoded bytes, actual model tokenizer with
    /// template overhead and context budget. Return actual input token count.
    /// Host must bound before allocation and never log payloads.
    fn validate(
        &mut self,
        model: &ModelBinding,
        task: &c::TaskRequest,
        params: &ai::TaskParameters,
        input: &InputBundle,
        inference: &InferenceRequest,
    ) -> Result<u64>;
}
pub struct UnavailableInputGate;
impl InputGate for UnavailableInputGate {
    fn with_inputs<T>(
        &mut self,
        _: &sdk::Assignment<'_>,
        _: &sdk::Execution<'_>,
        _: &ModelBinding,
        _: impl FnOnce(AuthorizedInputs, &mut dyn InputPolicy) -> Result<T>,
    ) -> Result<T> {
        Err(Error::Unsupported)
    }
}

/// Private immutable binding retained only in memory until settlement.
/// SDK journal is the only durable invocation/hold authority.
struct Attempt {
    task: c::TaskRequest,
    model: ModelBinding,
    correlation: c::LeaseCorrelation,
    parameters: ai::TaskParameters,
    input_tokens: u64,
    launch_utc_ms: u64,
    launch_mono_ms: u64,
    deadline_ms: u64,
    monotonic_deadline_ms: u64,
    collection_attempted: bool,
    staging: StagingState,
}

/// Private identity retained before the storage effect. The SDK journal is
/// still the only durable invocation authority. Neither an outer gate error
/// nor a stage error proves that storage did not happen.
struct StagingIdentity {
    report: ai::ResultReport,
    report_ref: c::PayloadRef,
}
enum StagingState {
    Absent,
    Uncertain(StagingIdentity),
    Stored(StagingIdentity),
    Accepted(StagingIdentity),
}
impl StagingState {
    fn unresolved(&self) -> bool {
        matches!(self, Self::Uncertain(_) | Self::Stored(_))
    }
    fn stored(&self) -> Option<&StagingIdentity> {
        match self {
            Self::Stored(identity) | Self::Accepted(identity) => Some(identity),
            _ => None,
        }
    }
}

/// Trusted output authorization. No storage/publication implementation.
/// Must authenticate live Grid hold/fence/intent, owner session, revocation,
/// output ticket(s), quotas, deadline and runtime binding under one boundary.
/// The callback is the only permitted staging path. A failure or timeout
/// after any staging effect is Uncertain; no replay. Host must durably bind
/// the exact original correlation and output/report refs before any effect,
/// retaining evidence of its disposition across crashes. The SDK journal
/// cannot recover domain storage identity on its own.
/// No callback if live source unavailable. Returned bytes/refs private only.
pub trait OutputGate {
    fn with_output<T>(
        &mut self,
        task: &c::TaskRequest,
        correlation: &c::LeaseCorrelation,
        model: &ModelBinding,
        deadline_ms: u64,
        monotonic_deadline_ms: u64,
        operation: impl FnOnce(OutputLive<'_>, &mut dyn OutputAccess) -> Result<T>,
    ) -> Result<T>;
}
/// Authenticated original assignment and exact current data policy. The host
/// owns these credentials privately; none are stored in Attempt or sent to runtime.
pub struct OutputLive<'a> {
    pub assignment: sdk::Assignment<'a>,
    pub policy: &'a c::DomainPolicy,
}
pub trait OutputAccess {
    /// Trusted live clock samples, not derived from runtime payload.
    fn now(&mut self) -> Result<(u64, u64)>;
    /// Validate actual output bytes, actual tokenizer/usage, constraints,
    /// credential/privacy guards on raw decoded and serialized values.
    /// Return exact newly authorized private output ref; no staging here.
    fn authorize(
        &mut self,
        task: &c::TaskRequest,
        model: &ModelBinding,
        parameters: &ai::TaskParameters,
        text: &DecodedText,
    ) -> Result<c::SignedDataTicket>;
    /// Separate exact private report ticket, including owner-scoped ref;
    /// no persistence effect in this authorization call.
    fn authorize_report(&mut self, report: &ai::ResultReport) -> Result<c::SignedDataTicket>;
    /// Authorize the canonical report and atomically stage private bytes and
    /// report for this exact task/lease. Verify live tickets/quota/clock and
    /// content guards at effect boundary. Ok = authenticated durable staging,
    /// NOT publication or release. No retry after ambiguous outcome.
    fn stage(
        &mut self,
        output: &c::PayloadRef,
        text: &[u8],
        report_ref: &c::PayloadRef,
        report: &[u8],
        deadline_ms: u64,
        monotonic_deadline_ms: u64,
    ) -> Result<()>;
}
pub struct UnavailableOutputGate;
impl OutputGate for UnavailableOutputGate {
    fn with_output<T>(
        &mut self,
        _: &c::TaskRequest,
        _: &c::LeaseCorrelation,
        _: &ModelBinding,
        _: u64,
        _: u64,
        _: impl FnOnce(OutputLive<'_>, &mut dyn OutputAccess) -> Result<T>,
    ) -> Result<T> {
        Err(Error::Unsupported)
    }
}

/// Private evidence for authenticated ingestion by AI Architect. No public
/// catalogue projection, hardware attestation or independent metering.
/// Host still binds terminal source/receipt and actual outcome before
/// aggregation. Runtime terminal alone does not qualify as completed sample.
pub struct RuntimeObservation {
    pub correlation: c::LeaseCorrelation,
    pub dimensions: ai::ExecutionDimensions,
    pub logical_status: ai::ResultStatus,
    pub ended_ms: u64,
    pub execution_ms: u64,
    pub ttft_ms: Option<u64>,
    pub prompt_tokens: u64,
    pub output_tokens: u64,
    pub ollama_decode_ns: Option<u64>,
}
pub struct StagedResult {
    pub report: ai::ResultReport,
    pub observation: RuntimeObservation,
}

/// Exact SDK wrapper: the only Executor supplied to the SDK by AiWorker.
/// No exposed direct invoke or bypass of durable claim.
struct Adapter<'a, R, G> {
    runtime: &'a mut R,
    gate: &'a mut G,
    assignment: Option<&'a sdk::Assignment<'a>>,
    model: Option<&'a ModelBinding>,
    attempts: &'a mut BTreeMap<c::LeaseId, Attempt>,
    data_audience: c::ServiceId,
}
impl<R: RuntimeHost, G: InputGate> sdk::Executor for Adapter<'_, R, G> {
    fn start(&mut self, execution: sdk::Execution<'_>) -> Result<()> {
        let a = self.assignment.ok_or(Error::Unsupported)?;
        let model = self.model.ok_or(Error::Unsupported)?;
        if execution.task != a.task
            || execution.profile != &model.descriptor().identity()?
            || execution.correlation != &c::LeaseCorrelation::from_hold(a.hold)?
            || execution.resources != &a.hold.resources
            || self.attempts.contains_key(&execution.correlation.lease)
        {
            return Err(Error::Correlation);
        }
        if self.attempts.len() >= MAX_ATTEMPTS {
            return Err(Error::Limit);
        }
        let mut invoked = false;
        let mut launched = false;
        let result = self
            .gate
            .with_inputs(a, &execution, model, |authorized, policy| {
                invoked = true;
                let (utc, mono) = policy.now()?;
                if utc >= execution.deadline_ms || mono >= execution.monotonic_deadline_ms {
                    return Err(Error::Stale);
                }
                authorized.bind(a, self.data_audience, utc, execution.deadline_ms)?;
                let bundle = &authorized.bundle;
                let (params, inference) = encode_inference(model, execution.task, bundle)?;
                let input_tokens =
                    policy.validate(model, execution.task, &params, bundle, &inference)?;
                let ai::Parameters::Llm { max_output_tokens } = params.parameters else {
                    return Err(Error::Unsupported);
                };
                if input_tokens == 0
                    || input_tokens
                        .checked_add(u64::from(max_output_tokens))
                        .ok_or(Error::Limit)?
                        > model.context_tokens()
                {
                    return Err(Error::Limit);
                }
                // Reverify actual installed artifact/config within live boundary,
                // not just the commitment checked at registration. Host launch
                // must also recheck clocks at the physical effect.
                model.bind_evidence(&self.runtime.verify_model(model)?)?;
                let (edge_utc, edge_mono) = policy.now()?;
                if edge_utc < utc
                    || edge_mono < mono
                    || edge_utc >= execution.deadline_ms
                    || edge_mono >= execution.monotonic_deadline_ms
                {
                    return Err(Error::Stale);
                }
                authorized.bind(a, self.data_audience, edge_utc, execution.deadline_ms)?;
                self.attempts.insert(
                    execution.correlation.lease,
                    Attempt {
                        task: execution.task.clone(),
                        model: model.clone(),
                        correlation: execution.correlation.clone(),
                        parameters: params,
                        input_tokens,
                        launch_utc_ms: edge_utc,
                        launch_mono_ms: edge_mono,
                        deadline_ms: execution.deadline_ms,
                        monotonic_deadline_ms: execution.monotonic_deadline_ms,
                        collection_attempted: false,
                        staging: StagingState::Absent,
                    },
                );
                let outcome = self.runtime.launch(Launch {
                    model,
                    correlation: execution.correlation,
                    resources: execution.resources,
                    inference: &inference,
                    deadline_ms: execution.deadline_ms,
                    monotonic_deadline_ms: execution.monotonic_deadline_ms,
                });
                launched = outcome.is_ok();
                outcome
            });
        if !invoked {
            return result.and(Err(Error::Unauthorized));
        }
        if !launched {
            return result.and(Err(Error::Uncertain));
        }
        result
    }
    fn cancel(&mut self, c: &c::LeaseCorrelation) -> Result<()> {
        // Custody of process identity, including recovery-only stores, is
        // independent of in-memory Attempt. Never infer stop from missing.
        self.runtime.cancel(c)
    }
}
struct CancelAdapter<'a, R>(&'a mut R);
impl<R: RuntimeHost> sdk::Executor for CancelAdapter<'_, R> {
    fn start(&mut self, _: sdk::Execution<'_>) -> Result<()> {
        Err(Error::RecoveryOnly)
    }
    fn cancel(&mut self, c: &c::LeaseCorrelation) -> Result<()> {
        self.0.cancel(c)
    }
}

/// Independent positive stop authority is still the SDK's trust boundary.
/// Check AI report binding before allowing a successful terminal ACK.
struct AckGuard<'a, S> {
    authority: &'a mut S,
    attempt: &'a Attempt,
    expected: &'a c::LeaseCorrelation,
    checked: Option<c::TerminalAck>,
}
impl<S: sdk::OriginalStopAuthority> AckGuard<'_, S> {
    fn check(&self, ack: &c::TerminalAck) -> Result<()> {
        ack.validate()?;
        if &ack.correlation != self.expected || ack.correlation != self.attempt.correlation {
            return Err(Error::Correlation);
        }
        if self.attempt.staging.unresolved() {
            return Err(Error::Uncertain);
        }
        match ack.terminal {
            c::TerminalState::Completed | c::TerminalState::Partial => {
                let StagingState::Accepted(identity) = &self.attempt.staging else {
                    return Err(Error::Unauthorized);
                };
                let report = &identity.report;
                report.bind_success_ack(
                    ack,
                    &self.attempt.task,
                    self.attempt.model.descriptor(),
                    &self.attempt.parameters,
                )?;
            }
            _ => {
                if ack.result.is_some() {
                    return Err(Error::Correlation);
                }
                // A previously staged success must not be relabeled by a
                // different terminal ACK; supervisor must resolve explicitly.
                if !matches!(&self.attempt.staging, StagingState::Absent) {
                    return Err(Error::Conflict);
                }
            }
        }
        Ok(())
    }
}
impl<S: sdk::OriginalStopAuthority> sdk::OriginalStopAuthority for AckGuard<'_, S> {
    fn stopped(&mut self, c: &c::LeaseCorrelation) -> Result<c::TerminalAck> {
        if c != self.expected {
            return Err(Error::Correlation);
        }
        let ack = self.authority.stopped(c)?;
        self.check(&ack)?;
        self.checked = Some(ack.clone());
        Ok(ack)
    }
    fn sign_ack(&mut self, ack: &c::TerminalAck) -> Result<[u8; 64]> {
        if self.checked.as_ref() != Some(ack) {
            return Err(Error::Correlation);
        }
        self.check(ack)?;
        self.authority.sign_ack(ack)
    }
}

/// Single host-wide SDK journal, shared across the registered AI aliases.
/// No second durable store, no background scheduler, no raw public API.
pub struct AiWorker<R> {
    sdk: sdk::Worker,
    runtime: R,
    models: BTreeMap<c::WorkerId, BTreeMap<c::Digest, ModelBinding>>,
    attempts: BTreeMap<c::LeaseId, Attempt>,
    recovery_only: bool,
    data_audience: c::ServiceId,
}
impl<R: RuntimeHost> AiWorker<R> {
    pub fn create(
        dir: &Path,
        host: c::HostId,
        grid: c::ServiceId,
        data_audience: c::ServiceId,
        custody: &mut impl sdk::Custody,
        runtime: R,
    ) -> Result<Self> {
        if data_audience.0 == [0; 16] {
            return Err(Error::Invalid);
        }
        Ok(Self {
            sdk: sdk::Worker::create(dir, host, grid, custody)?,
            runtime,
            models: BTreeMap::new(),
            attempts: BTreeMap::new(),
            recovery_only: false,
            data_audience,
        })
    }
    pub fn open_recovery(
        dir: &Path,
        host: c::HostId,
        grid: c::ServiceId,
        data_audience: c::ServiceId,
        custody: &mut impl sdk::Custody,
        runtime: R,
    ) -> Result<Self> {
        if data_audience.0 == [0; 16] {
            return Err(Error::Invalid);
        }
        Ok(Self {
            sdk: sdk::Worker::open_recovery(dir, host, grid, custody)?,
            runtime,
            models: BTreeMap::new(),
            attempts: BTreeMap::new(),
            recovery_only: true,
            data_audience,
        })
    }
    /// Register only exact private local bindings that the host verified.
    /// Declaration remains declaration; SDK checks authentic Grid observation.
    /// No browser custody yet (LOXI41), so WebLLM is not advertised.
    pub fn register(
        &mut self,
        inventory: &c::ResourceInventory,
        announcement: &c::WorkerAnnouncement,
        bindings: Vec<ModelBinding>,
        channel: &mut impl sdk::RegistrationChannel,
    ) -> Result<()> {
        if self.recovery_only {
            return Err(Error::RecoveryOnly);
        }
        if bindings.is_empty() || bindings.len() > MAX_MODELS_PER_WORKER {
            return Err(Error::Limit);
        }
        if self.models.contains_key(&announcement.worker) {
            return Err(Error::Busy);
        }
        inventory.validate()?;
        announcement.validate()?;
        let mut models = BTreeMap::new();
        let mut caps = Vec::new();
        for model in bindings {
            if model.runtime() == RuntimeKind::WebLlm {
                return Err(Error::Unsupported);
            }
            let reference = model.reference()?;
            caps.extend(model.descriptor().capability_ids()?);
            if models.insert(reference.identity, model).is_some() {
                return Err(Error::Conflict);
            }
        }
        caps.sort();
        caps.dedup();
        if announcement.declared_profiles.0 != models.keys().copied().collect::<Vec<_>>()
            || announcement.declared_capabilities.0 != caps
        {
            return Err(Error::Correlation);
        }
        for model in models.values() {
            model.bind_evidence(&self.runtime.verify_model(model)?)?;
        }
        self.sdk.register(inventory, announcement, channel)?;
        self.models.insert(announcement.worker, models);
        Ok(())
    }
    pub fn invoke(
        &mut self,
        a: &sdk::Assignment<'_>,
        gate: &mut impl sdk::LiveGate,
        inputs: &mut impl InputGate,
    ) -> Result<sdk::Invocation> {
        a.task.validate()?;
        if a.task.key.domain.0 .0 != ai::DOMAIN
            || a.task.requirement.operation != ai::Operation::Llm.qualified()
        {
            return Err(Error::Unsupported);
        }
        if self.recovery_only {
            // SDK allows historical structural dedup only, never start.
            return self
                .sdk
                .invoke(a, gate, &mut CancelAdapter(&mut self.runtime));
        }
        let model = self
            .models
            .get(&a.hold.worker)
            .and_then(|m| m.get(&a.task.requirement.profile.identity))
            .ok_or(Error::Unsupported)?;
        if model.reference()? != a.task.requirement.profile
            || a.admission.body.profile != a.task.requirement.profile
            || a.task.requirement.parameters.as_ref().is_none_or(|p| {
                p.schema != ai::TaskParameters::schema()
                    || p.bytes == 0
                    || p.bytes > ai::MAX_TASK_PARAMETERS_BYTES as u64
            })
            || a.task
                .requirement
                .inputs
                .0
                .iter()
                .any(|p| p.schema != ai::PayloadFormat::TextPlain.schema())
        {
            return Err(Error::Correlation);
        }
        let mut adapter = Adapter {
            runtime: &mut self.runtime,
            gate: inputs,
            assignment: Some(a),
            model: Some(model),
            attempts: &mut self.attempts,
            data_audience: self.data_audience,
        };
        self.sdk.invoke(a, gate, &mut adapter)
    }
    pub fn status(&self, c: &c::LeaseCorrelation) -> Result<sdk::InvocationStatus> {
        self.sdk.status(c)
    }
    pub fn cancel(
        &mut self,
        c: &c::LeaseCorrelation,
        gate: &mut impl sdk::ControlGate,
    ) -> Result<()> {
        self.sdk
            .cancel(c, gate, &mut CancelAdapter(&mut self.runtime))
    }
    pub fn watchdog(&mut self, now: u64, mono: u64) -> Result<usize> {
        self.sdk
            .watchdog(now, mono, &mut CancelAdapter(&mut self.runtime))
    }
    pub fn invalidate(&mut self) -> Result<usize> {
        self.sdk.invalidate(&mut CancelAdapter(&mut self.runtime))
    }
    pub fn data_access(
        &self,
        a: &sdk::Assignment<'_>,
        ticket: &c::SignedDataTicket,
        audience: c::ServiceId,
        direction: c::DataAccess,
    ) -> Result<()> {
        if audience != self.data_audience {
            return Err(Error::Correlation);
        }
        self.sdk.data_access(a, ticket, audience, direction)
    }
    /// One explicit read of a pending terminal, then at most one staging
    /// attempt. No result after Unknown/CancelRequested or expiry. Gate must
    /// be real; the unavailable adapter cannot read runtime data or stage.
    pub fn collect(
        &mut self,
        c: &c::LeaseCorrelation,
        gate: &mut impl OutputGate,
    ) -> Result<Option<StagedResult>> {
        if self.recovery_only {
            return Err(Error::RecoveryOnly);
        }
        if self.sdk.status(c)?.state != sdk::InvocationState::Running {
            return Err(Error::Uncertain);
        }
        let a = self.attempts.get_mut(&c.lease).ok_or(Error::Missing)?;
        if a.correlation != *c {
            return Err(Error::Correlation);
        }
        if a.collection_attempted {
            return Err(Error::Uncertain);
        }
        let mut invoked = false;
        let mut read_started = false;
        let mut pending = false;
        // Close collection before entering privileged code. An unwind must
        // not reopen a possibly consumed runtime terminal or staging effect.
        a.collection_attempted = true;
        let result = gate.with_output(
            &a.task,
            c,
            &a.model,
            a.deadline_ms,
            a.monotonic_deadline_ms,
            |live, access| {
                invoked = true;
                let assignment = &live.assignment;
                if assignment.task != &a.task
                    || c::LeaseCorrelation::from_hold(assignment.hold)? != *c
                {
                    return Err(Error::Correlation);
                }
                let (utc, mono) = access.now()?;
                if utc < a.launch_utc_ms
                    || mono < a.launch_mono_ms
                    || utc >= a.deadline_ms
                    || mono >= a.monotonic_deadline_ms
                {
                    return Err(Error::Stale);
                }
                assignment.grant.validate()?;
                assignment.admission.validate()?;
                live.policy
                    .permits_task(&a.task, &a.model.descriptor().identity()?)?;
                live.policy
                    .permits_credential(&assignment.grant.body.context)?;
                live.policy
                    .permits_credential(&assignment.admission.body.context)?;
                assignment.grant.body.context.validity.live(utc, 0)?;
                assignment.admission.body.context.validity.live(utc, 0)?;
                if assignment.grant.body.key != a.task.key
                    || assignment.grant.body.requirement_digest != a.task.semantic_digest()?
                    || assignment.admission.body.grant_digest != c::digest(&assignment.grant.body)?
                    || assignment.admission.body.policy_digest != c::digest(live.policy)?
                {
                    return Err(Error::Correlation);
                }
                assignment
                    .intent
                    .bind(assignment.hold, &assignment.admission.body, utc)?;
                read_started = true;
                let Some(terminal) = self.runtime.terminal(c, crate::MAX_RUNTIME_FRAME)? else {
                    pending = true; // authenticated pending, no terminal consumed
                    return Ok(None);
                };
                // Once a terminal is consumed, any failure is conservatively
                // non-repeatable. The runtime may have lost its original frame.
                if terminal.correlation != *c
                    || terminal.started_mono_ms < a.launch_mono_ms
                    || terminal.started_mono_ms > terminal.ended_mono_ms
                    || terminal.ended_mono_ms > mono
                    || terminal.ended_mono_ms >= a.monotonic_deadline_ms
                    || terminal.ended_utc_ms < a.launch_utc_ms
                    || terminal.ended_utc_ms > utc
                    || terminal.ended_utc_ms >= a.deadline_ms
                    || terminal
                        .first_text_mono_ms
                        .is_some_and(|t| t < terminal.started_mono_ms || t > terminal.ended_mono_ms)
                {
                    return Err(Error::Correlation);
                }
                a.model
                    .bind_evidence(&self.runtime.verify_model(&a.model)?)?;
                let text = decode_inference(&a.model, &a.parameters, &terminal.response)?;
                if text.prompt_tokens() != a.input_tokens {
                    return Err(Error::Correlation);
                }
                let ticket = access.authorize(&a.task, &a.model, &a.parameters, &text)?;
                let reference = ticket.body.payload.clone();
                bind_ticket(
                    assignment,
                    live.policy,
                    &ticket,
                    self.data_audience,
                    c::DataAccess::StageWrite,
                    &reference,
                    utc,
                    a.deadline_ms,
                )?;
                a.parameters.validate_new_output_at(
                    &a.task,
                    a.model.descriptor(),
                    0,
                    &reference,
                )?;
                let output = ai::ResultOutput {
                    kind: ai::OutputKind::Text,
                    payload: reference.clone(),
                };
                output.verify_bytes(text.text().as_bytes())?;
                let report = ai::ResultReport {
                    key: a.task.key.clone(),
                    request_digest: a.task.semantic_digest()?,
                    profile: a.task.requirement.profile.clone(),
                    operation: ai::Operation::Llm,
                    status: text.status(),
                    outputs: ai::List(vec![output]),
                    error: None,
                };
                report.bind(&a.task, a.model.descriptor(), &a.parameters)?;
                let frame = ai::encode(&report)?;
                let report_ticket = access.authorize_report(&report)?;
                let report_ref = report_ticket.body.payload.clone();
                if report_ref != report.reference(report_ref.id)?
                    || report_ref.id == reference.id
                    || a.task
                        .requirement
                        .parameters
                        .iter()
                        .chain(&a.task.requirement.inputs.0)
                        .any(|r| r.id == report_ref.id)
                    || report_ticket.body.ticket == ticket.body.ticket
                {
                    return Err(Error::Correlation);
                }
                let elapsed = terminal.ended_mono_ms - terminal.started_mono_ms;
                let ttft = if a.model.runtime() == RuntimeKind::Ollama {
                    terminal
                        .first_text_mono_ms
                        .map(|t| t - terminal.started_mono_ms)
                } else {
                    None
                };
                let decode = if a.model.runtime() == RuntimeKind::Ollama
                    && ttft.is_some()
                    && text.status() == ai::ResultStatus::Completed
                {
                    text.decode_duration_ns()
                        .filter(|n| u128::from(*n) <= u128::from(elapsed) * 1_000_000)
                } else {
                    None
                };
                let observation = RuntimeObservation {
                    correlation: c.clone(),
                    dimensions: a
                        .model
                        .descriptor()
                        .execution_dimensions(ai::Operation::Llm, ai::Modality::Text)?,
                    logical_status: text.status(),
                    ended_ms: terminal.ended_utc_ms,
                    execution_ms: elapsed,
                    ttft_ms: ttft,
                    prompt_tokens: text.prompt_tokens(),
                    output_tokens: text.output_tokens(),
                    ollama_decode_ns: decode,
                };
                let (final_utc, final_mono) = access.now()?;
                if final_utc < utc
                    || final_mono < mono
                    || final_utc >= a.deadline_ms
                    || final_mono >= a.monotonic_deadline_ms
                    || final_mono < terminal.ended_mono_ms
                {
                    return Err(Error::Stale);
                }
                bind_ticket(
                    assignment,
                    live.policy,
                    &ticket,
                    self.data_audience,
                    c::DataAccess::StageWrite,
                    &reference,
                    final_utc,
                    a.deadline_ms,
                )?;
                bind_ticket(
                    assignment,
                    live.policy,
                    &report_ticket,
                    self.data_audience,
                    c::DataAccess::StageWrite,
                    &report_ref,
                    final_utc,
                    a.deadline_ms,
                )?;
                a.staging = StagingState::Uncertain(StagingIdentity {
                    report: report.clone(),
                    report_ref: report_ref.clone(),
                });
                access.stage(
                    &reference,
                    text.text().as_bytes(),
                    &report_ref,
                    &frame,
                    a.deadline_ms,
                    a.monotonic_deadline_ms,
                )?;
                // Keep the actual identity even if the gate discards its
                // callback result or fails while leaving its boundary.
                let StagingState::Uncertain(identity) =
                    std::mem::replace(&mut a.staging, StagingState::Absent)
                else {
                    unreachable!("stage identity installed before effect");
                };
                a.staging = StagingState::Stored(identity);
                Ok(Some(StagedResult {
                    report,
                    observation,
                }))
            },
        );
        if !invoked {
            a.collection_attempted = false;
            return result.and(Err(Error::Unauthorized));
        }
        match result {
            Ok(Some(r)) if read_started && !pending => {
                let Some(identity) = a.staging.stored() else {
                    return Err(Error::Uncertain);
                };
                if identity.report != r.report
                    || r.report.reference(identity.report_ref.id).ok().as_ref()
                        != Some(&identity.report_ref)
                {
                    return Err(Error::Uncertain);
                }
                let StagingState::Stored(identity) =
                    std::mem::replace(&mut a.staging, StagingState::Absent)
                else {
                    unreachable!("first accepted staging");
                };
                a.staging = StagingState::Accepted(identity);
                Ok(Some(r))
            }
            Ok(None) if pending && matches!(&a.staging, StagingState::Absent) => {
                a.collection_attempted = false;
                Ok(None)
            }
            Err(e) if !read_started && matches!(&a.staging, StagingState::Absent) => {
                // No terminal read or stage was called; retrying this
                // authorization boundary cannot replay a storage effect.
                a.collection_attempted = false;
                Err(e)
            }
            _ => Err(Error::Uncertain),
        }
    }
    pub fn terminal_ack(
        &mut self,
        c: &c::LeaseCorrelation,
        authority: &mut impl sdk::OriginalStopAuthority,
    ) -> Result<sdk::SignedAck> {
        if self.recovery_only {
            return Err(Error::RecoveryOnly);
        }
        let attempt = self.attempts.get(&c.lease).ok_or(Error::Unauthorized)?;
        if attempt.correlation != *c {
            return Err(Error::Correlation);
        }
        if attempt.staging.unresolved() {
            return Err(Error::Uncertain);
        }
        self.sdk.terminal_ack(
            c,
            &mut AckGuard {
                authority,
                attempt,
                expected: c,
                checked: None,
            },
        )
    }
    pub fn settle(
        &mut self,
        proof: &c::ReleaseProof,
        receipt: &c::SettlementReceipt,
        authority: &mut impl sdk::SettlementAuthority,
    ) -> Result<c::SettlementReceipt> {
        let c = proof.correlation();
        if let Some(attempt) = self.attempts.get(&c.lease) {
            if attempt.correlation != *c {
                return Err(Error::Correlation);
            }
            if attempt.staging.unresolved() {
                return Err(Error::Uncertain);
            }
        }
        // Generic Recovery proves physical cessation, not the disposition
        // of the exact private AI output/report. After restart that identity
        // is unavailable locally. Do not release an active row on generic
        // Recovery when staging may have occurred. A prior durable exact ACK
        // and authenticated receipt replay still use the SDK's own checks.
        if matches!(proof, c::ReleaseProof::Recovery(_))
            && self.sdk.status(c)?.receipt.is_none()
            && (self.recovery_only
                || self
                    .attempts
                    .get(&c.lease)
                    .is_some_and(|attempt| !matches!(&attempt.staging, StagingState::Absent)))
        {
            return Err(Error::Uncertain);
        }
        let result = self.sdk.settle(proof, receipt, authority)?;
        self.attempts.remove(&result.correlation.lease);
        Ok(result)
    }
}
