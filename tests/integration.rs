//! Adapted local fixture infrastructure from approved Worker SDK tests. Real pinned Grid, synthetic authority and live views.
//! No claim of remote authorization, physical attestation or production gate.
use ed25519_dalek::{Signer, SigningKey};
use loxi_ai_worker::{
    ai, core::*, sdk::*, AiWorker, AuthorizedInputs, DecodedText, InputBundle, InputGate,
    InputPolicy, Launch, ModelBinding, ModelEvidence, OutputAccess, OutputGate, OutputLive,
    RuntimeHost, RuntimeKind, RuntimeTerminal, UnavailableInputGate, UnavailableOutputGate,
    UnavailableRuntime,
};
use loxi_ai_worker::{Error, Result};
use loxi_orchestrator as grid;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
};
const NOW: u64 = 10_000;
const GRID: ServiceId = ServiceId([91; 16]);
const HOST: HostId = HostId([92; 16]);
const DATA: ServiceId = ServiceId([98; 16]);
fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}
fn d(n: u8) -> Digest {
    Digest([n; 32])
}
fn name(n: u8) -> Name {
    Name::new(if n <= 2 { "ai" } else { "foreign" }).unwrap()
}
fn q(n: u8, s: &str) -> QualifiedId {
    QualifiedId {
        domain: name(n),
        name: Name::new(s).unwrap(),
        version: 1,
    }
}
fn wid(n: u8) -> WorkerId {
    WorkerId([n + 10; 16])
}
fn owner(n: u8) -> Owner {
    Owner {
        authority: AuthorityId([if n <= 2 { 1 } else { 3 }; 16]),
        kind: OwnerKind::Client,
        subject: OwnerId([n + 20; 16]),
    }
}
fn window() -> Validity {
    Validity {
        issued_ms: 9_000,
        expires_ms: 40_000,
    }
}
fn context(n: u8, purpose: Purpose) -> CredentialContext {
    CredentialContext {
        domain: name(n),
        issuer: owner(n).authority,
        key: KeyId([if n <= 2 { 1 } else { 3 }; 16]),
        algorithm: SignatureAlgorithm::Ed25519,
        audience: if purpose == Purpose::DataAccess {
            Audience::DataPlane
        } else {
            Audience::Grid
        },
        audience_id: if purpose == Purpose::DataAccess {
            DATA
        } else {
            GRID
        },
        purpose,
        policy_generation: 1,
        validity: window(),
    }
}
fn sign<T: Canonical>(n: u8, body: &T) -> Signature {
    Signature(List(
        key(if n <= 2 { 1 } else { 3 })
            .sign(&encode(body).unwrap())
            .to_bytes()
            .to_vec(),
    ))
}
fn execution() -> ExecutionPolicy {
    ExecutionPolicy {
        retry: RetryPolicy::Never,
        payment: PaymentPolicy::FreeOnly,
        max_runtime_ms: 500,
    }
}
fn policy(n: u8) -> DomainPolicy {
    let scopes = [
        Purpose::OwnerGrant,
        Purpose::Admission,
        Purpose::Recovery,
        Purpose::DataAccess,
    ]
    .into_iter()
    .map(|purpose| {
        let c = context(n, purpose);
        KeyScope {
            issuer: c.issuer,
            key: c.key,
            algorithm: c.algorithm,
            audience: c.audience,
            audience_id: c.audience_id,
            purpose,
        }
    })
    .collect();
    DomainPolicy {
        domain: name(n),
        authority: owner(n).authority,
        generation: 1,
        operations: List(vec![if n <= 2 {
            ai::Operation::Llm.qualified()
        } else {
            q(n, "run")
        }]),
        profile_schemas: List(vec![profile(n).schema]),
        capabilities: profile(n).capabilities,
        payload_schemas: if n <= 2 {
            let mut v = vec![
                ai::TaskParameters::schema(),
                ai::PayloadFormat::TextPlain.schema(),
                ai::ResultReport::schema(),
            ];
            v.sort();
            List(v)
        } else {
            List(vec![q(n, "payload")])
        },
        keys: List(scopes),
        execution: execution(),
        freshness: FreshnessPolicy {
            report_ttl_ms: 5000,
            heartbeat_ttl_ms: 1000,
            issuance_skew_ms: 0,
        },
    }
}
fn model(n: u8) -> ModelBinding {
    let selector = if n == 1 {
        "fixture-qwen"
    } else {
        "fixture-ollama"
    };
    let kind = if n == 1 {
        RuntimeKind::LlamaCpp
    } else {
        RuntimeKind::Ollama
    };
    let l = |f, s| Some(ai::LabelField::commitment(f, s).unwrap());
    let p = ai::ProfileDescriptor {
        declaration: ai::ModelDeclaration {
            selector: l(ai::LabelField::Selector, selector),
            artifact: Some(d(n + 30)),
            version: l(ai::LabelField::Version, "v1"),
            quantization: l(ai::LabelField::Quantization, "q4"),
            runtime: l(ai::LabelField::Runtime, kind.label()),
            runtime_version: l(ai::LabelField::RuntimeVersion, "fixture-runtime;sha256:abababababababababababababababababababababababababababababababab"),
            context_tokens: Some(2048),
            input_modalities: Some(List(vec![ai::Modality::Text])),
            output_modalities: Some(List(vec![ai::Modality::Text])),
            operations: Some(List(vec![ai::Operation::Llm])),
            ..Default::default()
        },
    };
    ModelBinding::new(
        p,
        selector.into(),
        kind,
        "v1".into(),
        "q4".into(),
        "fixture-runtime;sha256:abababababababababababababababababababababababababababababababab"
            .into(),
    )
    .unwrap()
}
fn profile(n: u8) -> ProfileIdentity {
    if n <= 2 {
        model(n).descriptor().identity().unwrap()
    } else {
        ProfileIdentity {
            schema: q(n, "profile"),
            artifact: d(n + 30),
            descriptor: d(n + 40),
            capabilities: List(vec![q(n, "run")]),
        }
    }
}
fn parameters() -> ai::TaskParameters {
    ai::TaskParameters {
        objective: ai::Instruction::new("Compute seven plus five.").unwrap(),
        expected_result: Some(ai::Instruction::new("Return only the number.").unwrap()),
        parameters: ai::Parameters::Llm {
            max_output_tokens: 16,
        },
        inputs: List(vec![ai::InputSpec {
            role: ai::InputRole::Context,
            format: ai::PayloadFormat::TextPlain,
        }]),
        outputs: List(vec![ai::OutputSpec {
            kind: ai::OutputKind::Text,
            format: ai::PayloadFormat::TextPlain,
            max_bytes: 64,
        }]),
        required_capabilities: List(vec![]),
    }
}
fn payload(id: u8, bytes: &[u8]) -> PayloadRef {
    ai::PayloadFormat::TextPlain
        .reference(d(id), ai::content_digest(bytes), bytes.len() as u64)
        .unwrap()
}
fn amount() -> ResourceAmount {
    ResourceAmount {
        kind: ResourceKind::Cpu,
        unit: Unit::Millicores,
        amount: 1000,
    }
}
fn bounds() -> ResourceBounds {
    ResourceBounds {
        minimum: List(vec![amount()]),
    }
}
fn task(n: u8, id: u8) -> TaskRequest {
    TaskRequest {
        key: IdempotencyKey {
            domain: name(n),
            owner: owner(n),
            request: RequestId([id; 16]),
        },
        requirement: Requirement {
            operation: if n <= 2 {
                ai::Operation::Llm.qualified()
            } else {
                q(n, "run")
            },
            profile: profile(n).reference().unwrap(),
            required: if n <= 2 {
                parameters().required_ids().unwrap()
            } else {
                List(vec![q(n, "run")])
            },
            affinities: List(vec![]),
            resources: bounds(),
            inputs: if n <= 2 {
                List(vec![payload(71, b"owned context")])
            } else {
                List(vec![])
            },
            parameters: if n <= 2 {
                Some(parameters().reference(d(72)).unwrap())
            } else {
                None
            },
            window: window(),
            policy: execution(),
        },
    }
}
fn worker(n: u8) -> grid::WorkerPolicy {
    let slice = ResourceSlice {
        host: HOST,
        resource: ResourceId([n + 50; 16]),
        quantity: amount(),
        atoms: List(vec![ResourceId([93; 16])]),
    };
    let claim = ResourceClaim {
        slices: List(vec![slice]),
    };
    grid::WorkerPolicy {
        inventory: ResourceInventory {
            issuer: AuthorityId([94; 16]),
            worker: wid(n),
            host: HOST,
            generation: 1,
            validity: window(),
            slices: List(claim.slices.0.clone()),
        },
        claims: vec![claim],
        domains: BTreeSet::from([name(n)]),
        profiles: BTreeSet::from([profile(n).reference().unwrap().identity]),
        worker_key: key(n + 10).verifying_key(),
    }
}
fn registry() -> grid::Registry {
    let mut r = grid::Registry {
        grid: GRID,
        revision: 1,
        confirmed_through_ms: NOW,
        revocation: RevocationFreshness {
            max_staleness_ms: 10000,
        },
        policies: BTreeMap::new(),
        keys: BTreeMap::new(),
        owners: vec![],
        profiles: BTreeMap::new(),
        workers: BTreeMap::new(),
        supervisors: BTreeMap::new(),
    };
    for n in [1, 2, 3] {
        let p = profile(n);
        let reference = p.reference().unwrap();
        r.policies.insert(name(n), policy(n));
        r.keys.insert(
            (owner(n).authority, context(n, Purpose::OwnerGrant).key),
            grid::PublicKey::Ed25519(key(if n <= 2 { 1 } else { 3 }).verifying_key()),
        );
        r.owners.push(grid::OwnerSession {
            owner: owner(n),
            session: d(n + 60),
            expires_ms: 50_000,
        });
        r.profiles.insert(
            reference.identity,
            grid::ProfileOffer {
                profile: p.clone(),
                offer: Offer {
                    profile: reference,
                    capabilities: p.capabilities,
                    resources: bounds(),
                    validity: window(),
                    policy_generation: 1,
                },
            },
        );
        r.workers.insert(wid(n), worker(n));
        r.supervisors.insert(wid(n), key(n + 40).verifying_key());
    }
    r
}
#[derive(Clone)]
struct Clock;
impl grid::Clock for Clock {
    fn now_ms(&self) -> grid::Result<u64> {
        Ok(NOW)
    }
    fn monotonic_ms(&self) -> grid::Result<u64> {
        Ok(0)
    }
}
type SharedGrid = Rc<RefCell<grid::Grid<Clock>>>;
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-state");
        std::fs::create_dir_all(&root).unwrap();
        let mut r = [0; 16];
        getrandom::getrandom(&mut r).unwrap();
        let p = root.join(r.iter().map(|x| format!("{x:02x}")).collect::<String>());
        std::fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
struct FixtureCustody;
impl Custody for FixtureCustody {
    fn provision_virgin(&mut self, _: &Path, h: HostId, g: ServiceId) -> Result<()> {
        if h != HOST || g != GRID {
            return Err(Error::Unauthorized);
        }
        Ok(())
    }
    fn attach_existing(&mut self, p: &Path, h: HostId, g: ServiceId) -> Result<()> {
        self.provision_virgin(p, h, g)
    }
}
struct Channel {
    grid: SharedGrid,
    registrations: BTreeMap<WorkerId, Registration>,
    handles: BTreeMap<WorkerId, grid::SessionHandle>,
}
impl RegistrationChannel for Channel {
    fn register(
        &mut self,
        i: &ResourceInventory,
        a: &WorkerAnnouncement,
    ) -> Result<(Registration, u64)> {
        let n = [1, 2, 3].into_iter().find(|n| wid(*n) == a.worker).unwrap();
        assert_eq!(*i, worker(n).inventory);
        let mut g = self.grid.borrow_mut();
        let challenge = g.challenge(a.worker).map_err(|_| Error::Unauthorized)?;
        let sig = key(n + 10)
            .sign(&grid::registration_message(&challenge, a).unwrap())
            .to_bytes();
        let handle = g
            .register(&challenge, a.clone(), &sig)
            .map_err(|_| Error::Unauthorized)?;
        // Grid has no observation query. This is the known controlled clock
        // and exact registration fixture, never a production reconstruction.
        let observation = GridObservation {
            worker: a.worker,
            epoch: a.epoch,
            report: a.report,
            connection: handle.connection(),
            grid: GRID,
            announcement_digest: digest(a)?,
            inventory_digest: digest(i)?,
            authenticated_until_ms: i.validity.expires_ms.min(NOW + MAX_HEARTBEAT_TTL_MS),
            reported_ms: NOW,
            heartbeat_ms: NOW,
            observed_ms: NOW,
            availability: Availability::Idle,
        };
        let r = Registration {
            inventory: i.clone(),
            announcement: a.clone(),
            observation,
        };
        self.registrations.insert(a.worker, r.clone());
        self.handles.insert(a.worker, handle);
        Ok((r, NOW))
    }
}
fn announce(n: u8) -> WorkerAnnouncement {
    let w = worker(n);
    WorkerAnnouncement {
        worker: wid(n),
        epoch: EpochId([n + 15; 16]),
        report: ReportId([n + 16; 16]),
        declared_capabilities: profile(n).capabilities,
        declared_profiles: List(w.profiles.iter().copied().collect()),
        declared_affinities: List(vec![]),
        declared_resources: w.inventory.slices,
    }
}
#[derive(Clone)]
struct Envelope {
    task: TaskRequest,
    grant: SignedOwnerGrant,
    admission: SignedAdmission,
    hold: Hold,
    intent: DispatchIntent,
}
impl Envelope {
    fn as_assignment(&self) -> Assignment<'_> {
        Assignment {
            task: &self.task,
            grant: &self.grant,
            admission: &self.admission,
            hold: &self.hold,
            intent: &self.intent,
        }
    }
    fn correlation(&self) -> LeaseCorrelation {
        LeaseCorrelation::from_hold(&self.hold).unwrap()
    }
    fn persist_fixture(&self, dir: &Path) {
        for (n, b) in [
            ("task", encode(&self.task).unwrap()),
            ("grant", encode(&self.grant).unwrap()),
            ("admission", encode(&self.admission).unwrap()),
            ("hold", encode(&self.hold).unwrap()),
            ("intent", encode(&self.intent).unwrap()),
        ] {
            std::fs::write(dir.join(n), b).unwrap()
        }
    }
    fn from_fixture(dir: &Path) -> Self {
        let bytes = |n: &str| std::fs::read(dir.join(n)).unwrap();
        Self {
            task: decode(&bytes("task")).unwrap(),
            grant: decode(&bytes("grant")).unwrap(),
            admission: decode(&bytes("admission")).unwrap(),
            hold: decode(&bytes("hold")).unwrap(),
            intent: decode(&bytes("intent")).unwrap(),
        }
    }
}
#[derive(Default)]
struct Capture(Option<Envelope>);
impl grid::Transport for Capture {
    fn enqueue(&mut self, a: grid::Assignment<'_>) -> std::result::Result<(), ()> {
        assert!(self.0.is_none());
        self.0 = Some(Envelope {
            task: a.task.clone(),
            grant: a.grant.clone(),
            admission: a.admission.clone(),
            hold: a.hold.clone(),
            intent: a.intent.clone(),
        });
        Ok(())
    }
}
struct Harness {
    worker: AiWorker<FixtureRuntime>,
    runtime: Rc<RuntimeState>,
    channel: Channel,
    root: PathBuf,
}
impl Harness {
    fn new(root: &Path) -> Self {
        Self::with_crash(root, None)
    }
    fn with_crash(root: &Path, crash: Option<PathBuf>) -> Self {
        let grid = Rc::new(RefCell::new(
            grid::Grid::create(&root.join("grid"), registry(), Clock).unwrap(),
        ));
        let mut channel = Channel {
            grid,
            registrations: BTreeMap::new(),
            handles: BTreeMap::new(),
        };
        let runtime = Rc::new(RuntimeState::default());
        let mut worker_sdk = AiWorker::create(
            &root.join("worker"),
            HOST,
            GRID,
            DATA,
            &mut FixtureCustody,
            FixtureRuntime {
                state: runtime.clone(),
                journal: root.join("worker/state.v1"),
                crash,
            },
        )
        .unwrap();
        for n in [1, 2] {
            worker_sdk
                .register(
                    &worker(n).inventory,
                    &announce(n),
                    vec![model(n)],
                    &mut channel,
                )
                .unwrap();
        }
        channel
            .register(&worker(3).inventory, &announce(3))
            .unwrap();
        Self {
            worker: worker_sdk,
            runtime,
            channel,
            root: root.into(),
        }
    }
    fn dispatch(&self, n: u8, id: u8) -> Envelope {
        let t = task(n, id);
        let body = OwnerGrant {
            context: context(n, Purpose::OwnerGrant),
            grant: GrantId([id; 16]),
            key: t.key.clone(),
            requirement_digest: t.semantic_digest().unwrap(),
            session: d(n + 60),
        };
        let grant = SignedOwnerGrant {
            signature: sign(n, &body),
            body,
        };
        let mut g = self.channel.grid.borrow_mut();
        let body = g
            .propose(&t, &grant, context(n, Purpose::Admission))
            .unwrap();
        let admission = SignedAdmission {
            signature: sign(n, &body),
            body,
        };
        let outcome = g.admit(&t, &grant, &admission).unwrap();
        assert!(matches!(outcome, AdmissionOutcome::Held(_)));
        let mut capture = Capture::default();
        g.dispatch_once(&t, &grant, &mut capture).unwrap();
        let e = capture.0.unwrap();
        assert_eq!(
            g.entry(&t, &grant).unwrap().unwrap().state,
            TaskState::Dispatched
        );
        e
    }
    fn gate(&self, e: &Envelope) -> Gate {
        let r = self.channel.registrations[&e.hold.worker].clone();
        let n = [1, 2, 3]
            .into_iter()
            .find(|n| wid(*n) == e.hold.worker)
            .unwrap();
        Gate {
            registry: registry(),
            n,
            registration: r,
            hold: e.hold.clone(),
            intent: e.intent.clone(),
            calls: 0,
            fault: Fault::None,
            now: NOW,
        }
    }
    fn state(&self) -> Vec<u8> {
        std::fs::read(self.root.join("worker/state.v1")).unwrap()
    }
    fn ack_grid(&self, e: &Envelope, ack: &SignedAck) -> SettlementReceipt {
        let n = [1, 2, 3]
            .into_iter()
            .find(|n| wid(*n) == e.hold.worker)
            .unwrap();
        let sig = key(n + 40)
            .sign(&grid::control_message(grid::ControlRole::SupervisorAck, GRID, &ack.ack).unwrap())
            .to_bytes();
        self.channel
            .grid
            .borrow_mut()
            .ack(
                &self.channel.handles[&e.hold.worker],
                &ack.ack,
                &ack.signature,
                &sig,
            )
            .unwrap()
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    OwnerChanged,
    RevokedAfterFlush,
    ExpiryAfterFlush,
    MonoElapsedAfterFlush,
    ExpiryAtEdge,
    HoldChangedAfterFlush,
    ClockRollbackAfterFlush,
    UnavailableAfterFlush,
    WrongReport,
}
struct Gate {
    registry: grid::Registry,
    n: u8,
    registration: Registration,
    hold: Hold,
    intent: DispatchIntent,
    calls: usize,
    fault: Fault,
    now: u64,
}
struct FixtureEdgeClock(u64, u64);
impl EdgeClock for FixtureEdgeClock {
    fn sample(&self) -> Result<(u64, u64)> {
        Ok((self.0, self.1))
    }
}
impl LiveGate for Gate {
    fn with_live<T>(
        &mut self,
        a: &Assignment<'_>,
        op: impl FnOnce(LiveView<'_>) -> Result<T>,
    ) -> Result<T> {
        self.calls += 1;
        // Real canonical signatures and exact registry scope. The live hold,
        // intent and source serialization are controlled fixtures: no Grid API
        // yet exists to query them atomically at the worker invocation edge.
        let now = if self.calls >= 2 && self.fault == Fault::ExpiryAfterFlush {
            NOW + 500
        } else if self.calls >= 2 && self.fault == Fault::ClockRollbackAfterFlush {
            NOW - 1
        } else {
            self.now
        };
        if self.calls >= 2
            && matches!(
                self.fault,
                Fault::RevokedAfterFlush | Fault::UnavailableAfterFlush
            )
        {
            return Err(Error::Stale);
        }
        let owner_exp = self
            .registry
            .owner(a.task, a.grant, now)
            .map_err(|_| Error::Unauthorized)?;
        let p = self
            .registry
            .policies
            .get(&a.task.key.domain)
            .ok_or(Error::Unauthorized)?;
        p.permits_credential(&a.admission.body.context)?;
        self.registry
            .keys
            .get(&(
                a.admission.body.context.issuer,
                a.admission.body.context.key,
            ))
            .ok_or(Error::Unauthorized)?
            .verify(
                a.admission.body.context.algorithm,
                &encode(&a.admission.body)?,
                &a.admission.signature.0 .0,
            )
            .map_err(|_| Error::Unauthorized)?;
        let f = &self.registry.profiles[&a.task.requirement.profile.identity];
        let mut current = self.registration.clone();
        current.observation.availability = Availability::Held;
        if self.fault == Fault::WrongReport {
            current.observation.report = ReportId([99; 16])
        }
        let mut hold = self.hold.clone();
        if self.calls >= 2 && self.fault == Fault::HoldChangedAfterFlush {
            hold.slot_state = SlotState::Quarantined
        }
        let mut who = owner(self.n);
        if self.fault == Fault::OwnerChanged {
            who.subject = OwnerId([99; 16])
        }
        let mono = if self.calls >= 2 && self.fault == Fault::MonoElapsedAfterFlush {
            500
        } else {
            now.saturating_sub(NOW)
        };
        let edge = if self.calls >= 2 && self.fault == Fault::ExpiryAtEdge {
            FixtureEdgeClock(NOW + 500, 500)
        } else {
            FixtureEdgeClock(now, mono)
        };
        op(LiveView {
            owner: &who,
            owner_session: d(self.n + 60),
            owner_expires_ms: owner_exp,
            policy: p,
            profile: &f.profile,
            offer: &f.offer,
            registration: &current,
            original_observation: &self.registration.observation,
            active_hold: &hold,
            recorded_intent: &self.intent,
            now_ms: now,
            monotonic_ms: mono,
            edge_clock: &edge,
            confirmed_through_ms: self.registry.confirmed_through_ms,
            revocation: self.registry.revocation,
            runtime_deadline_ms: NOW + 500,
        })
    }
}
#[derive(Default)]
struct RuntimeState {
    starts: Cell<usize>,
    cancels: Cell<usize>,
    reads: Cell<usize>,
    verify_fail: Cell<bool>,
    wrong_evidence: Cell<bool>,
    launch_fail: Cell<bool>,
    terminal_fail: Cell<bool>,
    terminal: RefCell<Option<RuntimeTerminal>>,
}
struct FixtureRuntime {
    state: Rc<RuntimeState>,
    journal: PathBuf,
    crash: Option<PathBuf>,
}
impl RuntimeHost for FixtureRuntime {
    fn verify_model(&mut self, m: &ModelBinding) -> Result<ModelEvidence> {
        if self.state.verify_fail.get() {
            return Err(Error::Unauthorized);
        }
        if ![1, 2]
            .into_iter()
            .any(|n| model(n).reference().unwrap() == m.reference().unwrap())
        {
            return Err(Error::Correlation);
        }
        Ok(ModelEvidence {
            identity: m.descriptor().identity()?,
            runtime: m.runtime(),
            runtime_fingerprint: if self.state.wrong_evidence.get() {
                d(99)
            } else {
                m.runtime_fingerprint()
            },
            configured_context_tokens: m.context_tokens(),
        })
    }
    fn launch(&mut self, l: Launch<'_>) -> Result<()> {
        let state = std::fs::read(&self.journal).unwrap();
        assert!(std::str::from_utf8(&state[32..])
            .unwrap()
            .contains("Claimed"));
        assert_eq!(l.deadline_ms, NOW + 500);
        assert_eq!(l.monotonic_deadline_ms, 500);
        let body: serde_json::Value = serde_json::from_slice(l.inference.body()).unwrap();
        assert_eq!(body["model"], l.model.selector());
        assert!(
            body.get("tools").is_none() && body.get("url").is_none() && body.get("owner").is_none()
        );
        self.state.starts.set(self.state.starts.get() + 1);
        if let Some(root) = &self.crash {
            let mut file = std::fs::File::create(root.join("invoked")).unwrap();
            file.write_all(b"one").unwrap();
            file.sync_all().unwrap();
            std::process::exit(73);
        }
        if self.state.launch_fail.get() {
            Err(Error::Uncertain)
        } else {
            Ok(())
        }
    }
    fn cancel(&mut self, _: &LeaseCorrelation) -> Result<()> {
        self.state.cancels.set(self.state.cancels.get() + 1);
        Ok(())
    }
    fn terminal(&mut self, _: &LeaseCorrelation, max: usize) -> Result<Option<RuntimeTerminal>> {
        self.state.reads.set(self.state.reads.get() + 1);
        if self.state.terminal_fail.get() {
            return Err(Error::Uncertain);
        }
        let r = self.state.terminal.borrow_mut().take();
        if r.as_ref().is_some_and(|r| r.response.len() > max) {
            return Err(Error::Limit);
        }
        Ok(r)
    }
}
fn data_ticket(
    a: &Assignment<'_>,
    id: u8,
    direction: DataAccess,
    payload: PayloadRef,
) -> SignedDataTicket {
    let mut ctx = context(1, Purpose::DataAccess);
    ctx.validity.expires_ms = NOW + 500;
    let c = LeaseCorrelation::from_hold(a.hold).unwrap();
    let body = DataTicket {
        context: ctx,
        ticket: TicketId([id; 16]),
        key: c.key,
        grant: a.grant.body.grant,
        admission_digest: c.admission_digest,
        lease: c.lease,
        worker: c.worker,
        epoch: c.epoch,
        report: c.report,
        connection: c.connection,
        profile: a.admission.body.profile.clone(),
        resources_digest: c.resources_digest,
        fence: c.fence,
        access: direction,
        payload,
    };
    SignedDataTicket {
        signature: sign(1, &body),
        body,
    }
}
#[derive(Default)]
struct Inputs {
    calls: usize,
    deny: bool,
    wrong_bytes: bool,
    wrong_parameters: bool,
    wrong_ticket: bool,
    token_overflow: bool,
    expired: bool,
    secret: bool,
}
impl InputPolicy for Inputs {
    fn now(&mut self) -> Result<(u64, u64)> {
        Ok(if self.expired {
            (NOW + 500, 500)
        } else {
            (NOW, 0)
        })
    }
    fn validate(
        &mut self,
        _: &ModelBinding,
        _: &TaskRequest,
        _: &ai::TaskParameters,
        b: &InputBundle,
        i: &loxi_ai_worker::InferenceRequest,
    ) -> Result<u64> {
        if self.secret
            || b.inputs
                .iter()
                .any(|b| b.windows(6).any(|w| w == b"secret"))
            || i.body().windows(6).any(|w| w == b"secret")
        {
            return Err(Error::Unauthorized);
        }
        Ok(if self.token_overflow { 2048 } else { 20 })
    }
}
impl InputGate for Inputs {
    fn with_inputs<T>(
        &mut self,
        a: &Assignment<'_>,
        _: &Execution<'_>,
        _: &ModelBinding,
        op: impl FnOnce(AuthorizedInputs, &mut dyn InputPolicy) -> Result<T>,
    ) -> Result<T> {
        self.calls += 1;
        // Synthetic content+auth/tokenizer fixture only. No actual live data API.
        if self.deny {
            return Err(Error::Unauthorized);
        }
        let mut b = InputBundle {
            parameters: ai::encode(&parameters())?,
            inputs: vec![b"owned context".to_vec()],
        };
        if self.wrong_bytes {
            b.inputs[0] = b"foreign context".to_vec();
        }
        if self.wrong_parameters {
            b.parameters.push(0);
        }
        let mut tickets = a
            .task
            .requirement
            .parameters
            .iter()
            .chain(&a.task.requirement.inputs.0)
            .enumerate()
            .map(|(i, p)| data_ticket(a, 80 + i as u8, DataAccess::Read, p.clone()))
            .collect::<Vec<_>>();
        if self.wrong_ticket {
            tickets[0].body.fence += 1;
            tickets[0].signature = sign(1, &tickets[0].body);
        }
        op(
            AuthorizedInputs {
                bundle: b,
                policy: policy(1),
                tickets,
            },
            self,
        )
    }
}
#[derive(Default)]
struct Outputs {
    envelope: Option<Envelope>,
    calls: usize,
    stages: usize,
    deny: bool,
    wrong_ref: bool,
    expired: bool,
    stage_fail: bool,
    fail_after_stage: bool,
    panic_stage: bool,
    panic_after_stage: bool,
    staged_report: Option<ai::ResultReport>,
    wrong_digest: bool,
    secret: bool,
    wrong_ticket: bool,
    wrong_report: bool,
}
impl Outputs {
    fn for_envelope(e: &Envelope) -> Self {
        Self {
            envelope: Some(e.clone()),
            ..Default::default()
        }
    }
}
impl OutputGate for Outputs {
    fn with_output<T>(
        &mut self,
        _: &TaskRequest,
        _: &LeaseCorrelation,
        _: &ModelBinding,
        _: u64,
        _: u64,
        op: impl FnOnce(OutputLive<'_>, &mut dyn OutputAccess) -> Result<T>,
    ) -> Result<T> {
        self.calls += 1;
        if self.deny {
            return Err(Error::Unauthorized);
        }
        let e = self.envelope.clone().ok_or(Error::Unsupported)?;
        let p = policy(1);
        let result = op(
            OutputLive {
                assignment: e.as_assignment(),
                policy: &p,
            },
            self,
        );
        if self.panic_after_stage && self.staged_report.is_some() {
            panic!("fixture unwind after confirmed storage");
        }
        if self.fail_after_stage && self.staged_report.is_some() {
            return Err(Error::Unauthorized);
        }
        result
    }
}
impl OutputAccess for Outputs {
    fn now(&mut self) -> Result<(u64, u64)> {
        Ok(if self.expired {
            (NOW + 500, 500)
        } else {
            (NOW + 150, 150)
        })
    }
    fn authorize(
        &mut self,
        _: &TaskRequest,
        _: &ModelBinding,
        _: &ai::TaskParameters,
        t: &DecodedText,
    ) -> Result<SignedDataTicket> {
        if self.secret {
            return Err(Error::Unauthorized);
        }
        let mut r = payload(if self.wrong_ref { 71 } else { 75 }, t.text().as_bytes());
        if self.wrong_digest {
            r.content = d(99);
        }
        let e = self.envelope.as_ref().ok_or(Error::Unsupported)?;
        let mut t = data_ticket(&e.as_assignment(), 90, DataAccess::StageWrite, r);
        if self.wrong_ticket {
            t.body.fence += 1;
            t.signature = sign(1, &t.body);
        }
        Ok(t)
    }
    fn authorize_report(&mut self, report: &ai::ResultReport) -> Result<SignedDataTicket> {
        let e = self.envelope.as_ref().ok_or(Error::Unsupported)?;
        let r = report.reference(if self.wrong_report { d(71) } else { d(76) })?;
        Ok(data_ticket(
            &e.as_assignment(),
            91,
            DataAccess::StageWrite,
            r,
        ))
    }
    fn stage(
        &mut self,
        out: &PayloadRef,
        text: &[u8],
        report_ref: &PayloadRef,
        report: &[u8],
        _: u64,
        _: u64,
    ) -> Result<()> {
        self.stages += 1;
        assert_eq!(out.content, ai::content_digest(text));
        let r: ai::ResultReport = ai::decode(report).unwrap();
        assert_eq!(&r.outputs.0[0].payload, out);
        assert_eq!(*report_ref, r.reference(report_ref.id).unwrap());
        // Synthetic storage effect, including the lost-response case.
        self.staged_report = Some(r);
        if self.panic_stage {
            panic!("fixture unwind during storage response");
        }
        if self.stage_fail {
            Err(Error::Uncertain)
        } else {
            Ok(())
        }
    }
}
struct Control(bool);
impl ControlGate for Control {
    fn authorize_cancel(&mut self, _: &LeaseCorrelation) -> Result<()> {
        if self.0 {
            Ok(())
        } else {
            Err(Error::Unauthorized)
        }
    }
}
struct Stop {
    n: u8,
    positive: bool,
    c: LeaseCorrelation,
    terminal: TerminalState,
    result: Option<Digest>,
    signs: usize,
}
impl OriginalStopAuthority for Stop {
    fn stopped(&mut self, c: &LeaseCorrelation) -> Result<TerminalAck> {
        if !self.positive || *c != self.c {
            return Err(Error::Uncertain);
        }
        // Explicit independent-supervisor fixture, not physical proof.
        Ok(TerminalAck {
            correlation: c.clone(),
            terminal: self.terminal,
            evidence: EvidenceKind::OriginalProcessStopped,
            evidence_digest: d(95),
            result: self.result,
        })
    }
    fn sign_ack(&mut self, a: &TerminalAck) -> Result<[u8; 64]> {
        if !self.positive || a.correlation != self.c {
            return Err(Error::Unauthorized);
        }
        self.signs += 1;
        Ok(key(self.n + 10)
            .sign(&grid::control_message(grid::ControlRole::WorkerAck, GRID, a).unwrap())
            .to_bytes())
    }
}
struct ReceiptGate {
    proof: ReleaseProof,
    receipt: SettlementReceipt,
    allow: bool,
}
impl SettlementAuthority for ReceiptGate {
    fn authenticate_receipt(
        &mut self,
        h: &Hold,
        p: &ReleaseProof,
        r: &SettlementReceipt,
    ) -> Result<()> {
        if !self.allow || p != &self.proof || r != &self.receipt {
            return Err(Error::Unauthorized);
        }
        p.matches_hold(h)?;
        r.matches_proof(p)?;
        Ok(())
    }
}
fn terminal(c: &LeaseCorrelation, n: u8) -> RuntimeTerminal {
    let response = if n == 1 {
        br#"{"id":"fixture","object":"chat.completion","model":"fixture-qwen","choices":[{"index":0,"message":{"role":"assistant","content":"12"},"finish_reason":"stop"}],"usage":{"prompt_tokens":20,"completion_tokens":2}}"#.to_vec()
    } else {
        br#"{"model":"fixture-ollama","done":false,"message":{"role":"assistant","content":"1"}}
{"model":"fixture-ollama","done":true,"message":{"role":"assistant","content":"2"},"done_reason":"stop","prompt_eval_count":20,"eval_count":2,"eval_duration":50000000}
"#.to_vec()
    };
    RuntimeTerminal {
        correlation: c.clone(),
        response,
        started_mono_ms: 0,
        ended_mono_ms: 100,
        ended_utc_ms: NOW + 100,
        first_text_mono_ms: Some(25), // nonstreaming llama never emits TTFT
    }
}

#[test]
fn exact_ai_invoke_durable_dedup_result_ack_receipt_and_foreign_domain() {
    for n in [1, 2] {
        let temp = Temp::new();
        let mut h = Harness::new(&temp.0);
        let e = h.dispatch(n, 1);
        let c = e.correlation();
        let mut gate = h.gate(&e);
        let mut inputs = Inputs::default();
        assert_eq!(
            h.worker
                .invoke(&e.as_assignment(), &mut gate, &mut inputs)
                .unwrap(),
            Invocation::Started(c.clone())
        );
        assert_eq!(gate.calls, 2);
        assert_eq!(inputs.calls, 1);
        assert_eq!(h.runtime.starts.get(), 1);
        assert_eq!(
            h.worker
                .invoke(&e.as_assignment(), &mut gate, &mut inputs)
                .unwrap(),
            Invocation::Existing
        );
        assert_eq!(inputs.calls, 1);
        assert_eq!(h.runtime.starts.get(), 1);
        *h.runtime.terminal.borrow_mut() = Some(terminal(&c, n));
        let before = h.state();
        assert!(matches!(
            h.worker.collect(&c, &mut UnavailableOutputGate),
            Err(Error::Unsupported)
        ));
        assert_eq!(h.runtime.reads.get(), 0);
        assert_eq!(h.state(), before);
        let mut stop = Stop {
            n,
            positive: true,
            c: c.clone(),
            terminal: TerminalState::Completed,
            result: Some(d(96)),
            signs: 0,
        };
        assert!(h.worker.terminal_ack(&c, &mut stop).is_err());
        assert_eq!(stop.signs, 0);
        let mut outputs = Outputs::for_envelope(&e);
        let result = h.worker.collect(&c, &mut outputs).unwrap().unwrap();
        assert_eq!(outputs.stages, 1);
        assert_eq!(
            result.report.request_digest,
            e.task.semantic_digest().unwrap()
        );
        assert_eq!(result.report.profile, e.task.requirement.profile);
        assert_eq!(result.report.outputs.0[0].payload, payload(75, b"12"));
        assert_eq!(result.observation.execution_ms, 100);
        assert_eq!(result.observation.ended_ms, NOW + 100);
        assert_eq!(
            result.observation.logical_status,
            ai::ResultStatus::Completed
        );
        assert_eq!(
            result.observation.ttft_ms,
            if n == 2 { Some(25) } else { None }
        );
        assert_eq!(
            result.observation.ollama_decode_ns,
            if n == 2 { Some(50_000_000) } else { None }
        );
        assert_eq!(result.observation.output_tokens, 2);
        assert!(h.worker.collect(&c, &mut outputs).is_err());
        assert_eq!(outputs.stages, 1);
        stop.result = Some(ai::digest(&result.report).unwrap());
        stop.positive = false;
        assert!(h.worker.terminal_ack(&c, &mut stop).is_err());
        assert_eq!(stop.signs, 0);
        stop.positive = true;
        let ack = h.worker.terminal_ack(&c, &mut stop).unwrap();
        assert_eq!(
            h.worker.status(&c).unwrap().state,
            InvocationState::AckReady
        );
        assert!(h.worker.status(&c).unwrap().receipt.is_none());
        let receipt = h.ack_grid(&e, &ack);
        let proof = ReleaseProof::Ack(ack.ack);
        let mut rg = ReceiptGate {
            proof: proof.clone(),
            receipt: receipt.clone(),
            allow: false,
        };
        assert!(h.worker.settle(&proof, &receipt, &mut rg).is_err());
        assert!(h.worker.status(&c).unwrap().receipt.is_none());
        // Real Grid now offers the common physical atom to foreign domain.
        let foreign = h.dispatch(3, 2);
        let mut fg = h.gate(&foreign);
        let before = h.state();
        assert_eq!(
            h.worker
                .invoke(&foreign.as_assignment(), &mut fg, &mut inputs),
            Err(Error::Unsupported)
        );
        assert_eq!(h.state(), before);
        assert_eq!(h.runtime.starts.get(), 1);
        rg.allow = true;
        assert_eq!(h.worker.settle(&proof, &receipt, &mut rg).unwrap(), receipt);
        assert_eq!(h.worker.settle(&proof, &receipt, &mut rg).unwrap(), receipt);
        assert_eq!(h.worker.status(&c).unwrap().state, InvocationState::Settled);
    }
}

#[test]
fn reject_mismatch_and_live_gate_faults_before_any_runtime_data() {
    for fault in [
        Fault::OwnerChanged,
        Fault::WrongReport,
        Fault::RevokedAfterFlush,
        Fault::ExpiryAfterFlush,
        Fault::MonoElapsedAfterFlush,
        Fault::ExpiryAtEdge,
        Fault::HoldChangedAfterFlush,
        Fault::ClockRollbackAfterFlush,
        Fault::UnavailableAfterFlush,
    ] {
        let temp = Temp::new();
        let mut h = Harness::new(&temp.0);
        let e = h.dispatch(1, 1);
        let c = e.correlation();
        let mut gate = h.gate(&e);
        gate.fault = fault;
        let mut input = Inputs::default();
        let before = h.state();
        let outcome = h.worker.invoke(&e.as_assignment(), &mut gate, &mut input);
        assert_eq!(h.runtime.starts.get(), 0);
        assert_eq!(input.calls, 0);
        if matches!(fault, Fault::OwnerChanged | Fault::WrongReport) {
            assert!(outcome.is_err());
            assert_eq!(h.state(), before);
        } else {
            assert_eq!(outcome.unwrap(), Invocation::Uncertain(c.clone()));
            assert_eq!(h.worker.status(&c).unwrap().state, InvocationState::Unknown);
        }
    }
    let temp = Temp::new();
    let mut h = Harness::new(&temp.0);
    let e = h.dispatch(1, 1);
    let before = h.state();
    let mut bad = e.clone();
    bad.task.requirement.profile = model(2).reference().unwrap();
    let mut input = Inputs::default();
    let mut gate = h.gate(&e);
    assert!(h
        .worker
        .invoke(&bad.as_assignment(), &mut gate, &mut input)
        .is_err());
    bad = e.clone();
    bad.task.requirement.required.0.clear();
    assert!(h
        .worker
        .invoke(&bad.as_assignment(), &mut gate, &mut input)
        .is_err());
    assert_eq!(h.state(), before);
    assert_eq!(input.calls, 0);
}

#[test]
fn input_gate_bytes_quota_credential_expiry_and_runtime_verify_fail_closed() {
    for fault in 0..10 {
        let temp = Temp::new();
        let mut h = Harness::new(&temp.0);
        let e = h.dispatch(1, 1);
        let c = e.correlation();
        let mut gate = h.gate(&e);
        let mut inputs = Inputs::default();
        match fault {
            0 => inputs.deny = true,
            1 => inputs.wrong_bytes = true,
            2 => inputs.wrong_parameters = true,
            3 => inputs.token_overflow = true,
            4 => inputs.expired = true,
            5 => inputs.secret = true,
            6 => h.runtime.verify_fail.set(true),
            8 => h.runtime.wrong_evidence.set(true),
            9 => inputs.wrong_ticket = true,
            _ => {}
        }
        let outcome = if fault == 7 {
            h.worker
                .invoke(&e.as_assignment(), &mut gate, &mut UnavailableInputGate)
        } else {
            h.worker.invoke(&e.as_assignment(), &mut gate, &mut inputs)
        };
        assert_eq!(outcome.unwrap(), Invocation::Uncertain(c.clone()));
        assert_eq!(h.runtime.starts.get(), 0);
        assert_eq!(h.worker.status(&c).unwrap().state, InvocationState::Unknown);
        assert!(h.worker.status(&c).unwrap().receipt.is_none());
        assert!(h.worker.collect(&c, &mut Outputs::default()).is_err());
        assert_eq!(h.runtime.reads.get(), 0);
    }
}

#[test]
fn missing_live_gate_no_claim_and_registration_mismatch() {
    let temp = Temp::new();
    let mut h = Harness::new(&temp.0);
    let e = h.dispatch(1, 1);
    let before = h.state();
    let mut input = Inputs::default();
    assert_eq!(
        h.worker
            .invoke(&e.as_assignment(), &mut UnavailableLiveGate, &mut input),
        Err(Error::Unsupported)
    );
    assert_eq!(h.state(), before);
    assert_eq!(input.calls, 0);
    let temp = Temp::new();
    let mut w = AiWorker::create(
        &temp.0.join("worker"),
        HOST,
        GRID,
        DATA,
        &mut FixtureCustody,
        UnavailableRuntime,
    )
    .unwrap();
    let grid = Rc::new(RefCell::new(
        grid::Grid::create(&temp.0.join("grid"), registry(), Clock).unwrap(),
    ));
    let mut channel = Channel {
        grid,
        registrations: BTreeMap::new(),
        handles: BTreeMap::new(),
    };
    assert_eq!(
        w.register(
            &worker(1).inventory,
            &announce(1),
            vec![model(2)],
            &mut channel
        ),
        Err(Error::Correlation)
    );
    assert_eq!(
        w.register(
            &worker(1).inventory,
            &announce(1),
            vec![model(1)],
            &mut channel
        ),
        Err(Error::Unsupported)
    );
    assert!(channel.handles.is_empty());
}

#[test]
fn result_mismatch_or_uncertain_staging_never_replay_or_ack_success() {
    for fault in 0..10 {
        let temp = Temp::new();
        let mut h = Harness::new(&temp.0);
        let e = h.dispatch(1, 1);
        let c = e.correlation();
        let mut gate = h.gate(&e);
        assert!(matches!(
            h.worker
                .invoke(&e.as_assignment(), &mut gate, &mut Inputs::default())
                .unwrap(),
            Invocation::Started(_)
        ));
        let mut t = terminal(&c, 1);
        let mut o = Outputs::for_envelope(&e);
        match fault {
            0 => t.correlation.fence += 1,
            1 => t.response = b"{}".to_vec(),
            2 => o.wrong_ref = true,
            3 => o.wrong_digest = true,
            4 => o.stage_fail = true,
            5 => o.secret = true,
            6 => h.runtime.terminal_fail.set(true),
            8 => o.wrong_ticket = true,
            9 => o.wrong_report = true,
            _ => t.ended_mono_ms = 500,
        }
        *h.runtime.terminal.borrow_mut() = Some(t);
        assert!(h.worker.collect(&c, &mut o).is_err());
        assert_eq!(o.stages, if fault == 4 { 1 } else { 0 });
        let reads = h.runtime.reads.get();
        assert!(h.worker.collect(&c, &mut o).is_err());
        assert_eq!(h.runtime.reads.get(), reads);
        let mut stop = Stop {
            n: 1,
            positive: true,
            c: c.clone(),
            terminal: TerminalState::Completed,
            result: Some(d(96)),
            signs: 0,
        };
        assert!(h.worker.terminal_ack(&c, &mut stop).is_err());
        assert_eq!(stop.signs, 0);
        assert!(h.worker.status(&c).unwrap().receipt.is_none());
    }
}

#[test]
fn staged_result_gate_failure_cannot_sign_conflicting_ack() {
    for fault in 0..4 {
        exercise_staging_uncertainty(fault);
    }
}

fn exercise_staging_uncertainty(fault: u8) {
    let temp = Temp::new();
    let mut h = Harness::new(&temp.0);
    let e = h.dispatch(1, 1);
    let c = e.correlation();
    let mut gate = h.gate(&e);
    let mut inputs = Inputs::default();
    assert!(matches!(
        h.worker
            .invoke(&e.as_assignment(), &mut gate, &mut inputs)
            .unwrap(),
        Invocation::Started(_)
    ));
    *h.runtime.terminal.borrow_mut() = Some(terminal(&c, 1));
    let mut o = Outputs::for_envelope(&e);
    o.fail_after_stage = fault == 0;
    o.stage_fail = fault == 1;
    o.panic_stage = fault == 2;
    o.panic_after_stage = fault == 3;
    if fault < 2 {
        assert!(matches!(
            h.worker.collect(&c, &mut o),
            Err(Error::Uncertain)
        ));
    } else {
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = h.worker.collect(&c, &mut o);
        }))
        .is_err());
    }
    assert_eq!(o.stages, 1);
    let staged = o.staged_report.as_ref().unwrap();
    let digest = ai::digest(staged).unwrap();
    let mut stop = Stop {
        n: 1,
        positive: true,
        c: c.clone(),
        terminal: TerminalState::Failed,
        result: None,
        signs: 0,
    };
    let before = h.state();
    let mut wrong = c.clone();
    wrong.fence += 1;
    assert_eq!(
        h.worker.terminal_ack(&wrong, &mut stop).err(),
        Some(Error::Correlation)
    );
    assert!(h.worker.terminal_ack(&c, &mut stop).is_err());
    assert_eq!(stop.signs, 0);
    assert_eq!(h.state(), before);
    for terminal in [
        TerminalState::Cancelled,
        TerminalState::Completed,
        TerminalState::Partial,
    ] {
        stop.terminal = terminal;
        stop.result = match terminal {
            TerminalState::Completed | TerminalState::Partial => Some(digest),
            _ => None,
        };
        assert!(h.worker.terminal_ack(&c, &mut stop).is_err());
        assert_eq!(stop.signs, 0);
    }
    assert!(h.worker.status(&c).unwrap().receipt.is_none());
    assert!(h.worker.collect(&c, &mut o).is_err());
    assert_eq!(o.stages, 1);
    assert_eq!(h.runtime.reads.get(), 1);
    assert_eq!(
        h.worker
            .invoke(&e.as_assignment(), &mut gate, &mut inputs)
            .unwrap(),
        Invocation::Existing
    );
    assert_eq!(h.runtime.starts.get(), 1);
    h.worker.cancel(&c, &mut Control(true)).unwrap();
    assert_eq!(
        h.worker.status(&c).unwrap().state,
        InvocationState::CancelRequested
    );
    stop.terminal = TerminalState::Cancelled;
    stop.result = None;
    assert!(h.worker.terminal_ack(&c, &mut stop).is_err());
    assert_eq!(stop.signs, 0);
    // A structurally valid generic recovery proof/receipt lacks the exact
    // domain storage disposition. Even an accepting generic test authority
    // cannot be used to release this active AI row.
    let proof = ReleaseProof::Recovery(Reconciliation {
        correlation: c.clone(),
        recovery_binding_digest: d(97),
        recovery_commitment: e.hold.recovery_commitment,
        evidence: EvidenceKind::RecoveredStopped,
        evidence_digest: d(98),
    });
    let receipt = SettlementReceipt {
        correlation: c.clone(),
        receipt: ReceiptId([99; 16]),
        proof_digest: proof.proof_digest().unwrap(),
        evidence: EvidenceKind::RecoveredStopped,
        evidence_digest: d(98),
        settled_ms: NOW + 200,
    };
    proof.matches_hold(&e.hold).unwrap();
    receipt.matches_proof(&proof).unwrap();
    let mut rg = ReceiptGate {
        proof: proof.clone(),
        receipt: receipt.clone(),
        allow: true,
    };
    let before_recovery = h.state();
    assert_eq!(
        h.worker.settle(&proof, &receipt, &mut rg),
        Err(Error::Uncertain)
    );
    assert_eq!(h.state(), before_recovery);
    assert!(h.worker.status(&c).unwrap().receipt.is_none());
    assert_eq!(
        h.channel
            .grid
            .borrow_mut()
            .entry(&e.task, &e.grant)
            .unwrap()
            .unwrap()
            .state,
        TaskState::Dispatched
    );
    drop(h);
    let state = Rc::new(RuntimeState::default());
    let mut w = AiWorker::open_recovery(
        &temp.0.join("worker"),
        HOST,
        GRID,
        DATA,
        &mut FixtureCustody,
        FixtureRuntime {
            state: state.clone(),
            journal: temp.0.join("worker/state.v1"),
            crash: None,
        },
    )
    .unwrap();
    assert_eq!(w.status(&c).unwrap().state, InvocationState::Unknown);
    assert!(w.terminal_ack(&c, &mut stop).is_err());
    assert_eq!(stop.signs, 0);
    assert_eq!(w.settle(&proof, &receipt, &mut rg), Err(Error::Uncertain));
    assert!(w.status(&c).unwrap().receipt.is_none());
    assert!(w.collect(&c, &mut o).is_err());
    assert_eq!(o.stages, 1);
    assert_eq!(
        w.invoke(
            &e.as_assignment(),
            &mut UnavailableLiveGate,
            &mut Inputs::default()
        )
        .unwrap(),
        Invocation::Existing
    );
    assert_eq!(state.starts.get(), 0);
}

#[test]
fn failure_before_stage_can_settle_only_with_positive_original_stop() {
    let temp = Temp::new();
    let mut h = Harness::new(&temp.0);
    let e = h.dispatch(1, 1);
    let c = e.correlation();
    let mut gate = h.gate(&e);
    assert!(matches!(
        h.worker
            .invoke(&e.as_assignment(), &mut gate, &mut Inputs::default())
            .unwrap(),
        Invocation::Started(_)
    ));
    let mut o = Outputs::for_envelope(&e);
    // Authenticated pending reads are allowed; no terminal or stage consumed.
    assert!(h.worker.collect(&c, &mut o).unwrap().is_none());
    let mut t = terminal(&c, 1);
    t.response = b"{}".to_vec();
    *h.runtime.terminal.borrow_mut() = Some(t);
    assert!(h.worker.collect(&c, &mut o).is_err());
    assert_eq!(o.stages, 0);
    assert!(h.worker.collect(&c, &mut o).is_err());
    assert_eq!(h.runtime.reads.get(), 2);
    let mut stop = Stop {
        n: 1,
        positive: false,
        c: c.clone(),
        terminal: TerminalState::Failed,
        result: None,
        signs: 0,
    };
    assert!(h.worker.terminal_ack(&c, &mut stop).is_err());
    assert_eq!(stop.signs, 0);
    stop.positive = true;
    let ack = h.worker.terminal_ack(&c, &mut stop).unwrap();
    assert_eq!(stop.signs, 1);
    let receipt = h.ack_grid(&e, &ack);
    let proof = ReleaseProof::Ack(ack.ack);
    let mut rg = ReceiptGate {
        proof: proof.clone(),
        receipt: receipt.clone(),
        allow: true,
    };
    assert_eq!(h.worker.settle(&proof, &receipt, &mut rg).unwrap(), receipt);
    assert_eq!(h.worker.status(&c).unwrap().state, InvocationState::Settled);
}

#[test]
fn runtime_failure_cancel_timeout_and_recovery_no_release() {
    for fail in [false, true] {
        let temp = Temp::new();
        let mut h = Harness::new(&temp.0);
        let e = h.dispatch(1, 1);
        let c = e.correlation();
        h.runtime.launch_fail.set(fail);
        let mut gate = h.gate(&e);
        let s = h
            .worker
            .invoke(&e.as_assignment(), &mut gate, &mut Inputs::default())
            .unwrap();
        assert_eq!(h.runtime.starts.get(), 1);
        if fail {
            assert_eq!(s, Invocation::Uncertain(c.clone()));
            assert_eq!(h.worker.status(&c).unwrap().state, InvocationState::Unknown);
        } else {
            assert_eq!(s, Invocation::Started(c.clone()));
            assert_eq!(
                h.worker.cancel(&c, &mut Control(false)),
                Err(Error::Unauthorized)
            );
            assert_eq!(h.worker.watchdog(NOW, 500).unwrap(), 1);
            assert_eq!(
                h.worker.status(&c).unwrap().state,
                InvocationState::CancelRequested
            );
        }
        assert!(h.runtime.cancels.get() >= 1);
        assert!(h.worker.status(&c).unwrap().receipt.is_none());
        assert!(h.worker.collect(&c, &mut Outputs::default()).is_err());
        let mut stop = Stop {
            n: 1,
            positive: false,
            c: c.clone(),
            terminal: TerminalState::Cancelled,
            result: None,
            signs: 0,
        };
        assert!(h.worker.terminal_ack(&c, &mut stop).is_err());
        drop(h);
        let state = Rc::new(RuntimeState::default());
        let mut w = AiWorker::open_recovery(
            &temp.0.join("worker"),
            HOST,
            GRID,
            DATA,
            &mut FixtureCustody,
            FixtureRuntime {
                state: state.clone(),
                journal: temp.0.join("worker/state.v1"),
                crash: None,
            },
        )
        .unwrap();
        assert_eq!(w.status(&c).unwrap().state, InvocationState::Unknown);
        assert_eq!(
            w.invoke(
                &e.as_assignment(),
                &mut UnavailableLiveGate,
                &mut Inputs::default()
            )
            .unwrap(),
            Invocation::Existing
        );
        assert_eq!(state.starts.get(), 0);
        assert!(w.status(&c).unwrap().receipt.is_none());
        assert!(w.terminal_ack(&c, &mut stop).is_err());
    }
}

#[test]
fn sdk_data_access_unavailable_even_exact_ticket() {
    let temp = Temp::new();
    let mut h = Harness::new(&temp.0);
    let e = h.dispatch(1, 1);
    let c = e.correlation();
    let mut gate = h.gate(&e);
    h.worker
        .invoke(&e.as_assignment(), &mut gate, &mut Inputs::default())
        .unwrap();
    let mut ctx = context(1, Purpose::DataAccess);
    ctx.audience = Audience::DataPlane;
    ctx.audience_id = ServiceId([98; 16]);
    ctx.validity.expires_ms = e.intent.dispatch_deadline_ms;
    let body = DataTicket {
        context: ctx,
        ticket: TicketId([77; 16]),
        key: c.key.clone(),
        grant: e.grant.body.grant,
        admission_digest: c.admission_digest,
        lease: c.lease,
        worker: c.worker,
        epoch: c.epoch,
        report: c.report,
        connection: c.connection,
        profile: e.admission.body.profile.clone(),
        resources_digest: c.resources_digest,
        fence: c.fence,
        access: DataAccess::Read,
        payload: e.task.requirement.inputs.0[0].clone(),
    };
    let t = SignedDataTicket {
        signature: sign(1, &body),
        body,
    };
    assert_eq!(
        h.worker.data_access(
            &e.as_assignment(),
            &t,
            t.body.context.audience_id,
            DataAccess::Read
        ),
        Err(Error::Unsupported)
    );
    assert_eq!(h.runtime.reads.get(), 0);
}

#[test]
fn crash_helper() {
    let Some(root) = std::env::var_os("LOXI_AI_WORKER_TEST_CRASH_ROOT") else {
        return;
    };
    let root = PathBuf::from(root);
    let mut h = Harness::with_crash(&root, Some(root.clone()));
    let e = h.dispatch(1, 1);
    e.persist_fixture(&root);
    let mut gate = h.gate(&e);
    let _ = h
        .worker
        .invoke(&e.as_assignment(), &mut gate, &mut Inputs::default());
    panic!("crash fixture did not exit")
}

#[test]
fn abrupt_process_crash_after_durable_claim_never_restarts_runtime() {
    let temp = Temp::new();
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "crash_helper", "--nocapture"])
        .env("LOXI_AI_WORKER_TEST_CRASH_ROOT", &temp.0)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(73));
    assert_eq!(std::fs::read(temp.0.join("invoked")).unwrap(), b"one");
    let e = Envelope::from_fixture(&temp.0);
    let c = e.correlation();
    let state = Rc::new(RuntimeState::default());
    let mut w = AiWorker::open_recovery(
        &temp.0.join("worker"),
        HOST,
        GRID,
        DATA,
        &mut FixtureCustody,
        FixtureRuntime {
            state: state.clone(),
            journal: temp.0.join("worker/state.v1"),
            crash: None,
        },
    )
    .unwrap();
    assert_eq!(w.status(&c).unwrap().state, InvocationState::Unknown);
    assert_eq!(
        w.invoke(
            &e.as_assignment(),
            &mut UnavailableLiveGate,
            &mut UnavailableInputGate
        )
        .unwrap(),
        Invocation::Existing
    );
    assert_eq!(state.starts.get(), 0);
    assert!(w.status(&c).unwrap().receipt.is_none());
    assert!(w.collect(&c, &mut Outputs::default()).is_err());
}

#[test]
fn runtime_protocol_exact_model_terminal_and_no_tools() {
    use loxi_ai_worker::{decode_inference, encode_inference};
    let t = task(1, 1);
    let input = InputBundle {
        parameters: ai::encode(&parameters()).unwrap(),
        inputs: vec![b"owned context".to_vec()],
    };
    let (params, request) = encode_inference(&model(1), &t, &input).unwrap();
    assert_eq!(request.path(), "/v1/chat/completions");
    let value: serde_json::Value = serde_json::from_slice(request.body()).unwrap();
    assert_eq!(value["messages"].as_array().unwrap().len(), 3);
    assert_eq!(value["max_tokens"], 16);
    assert_eq!(value["stream"], false);
    assert!(value.get("tools").is_none());
    let raw=br#"{"id":"x","object":"chat.completion","model":"fixture-qwen","choices":[{"index":0,"message":{"role":"assistant","content":"12"},"finish_reason":"stop"}],"usage":{"prompt_tokens":20,"completion_tokens":2}}"#;
    assert_eq!(
        decode_inference(&model(1), &params, raw).unwrap().text(),
        "12"
    );
    let base = std::str::from_utf8(raw).unwrap();
    for bad in [
        base.replace("fixture-qwen", "other"),
        base.replace("\"stop\"", "\"tool_calls\""),
        base.replace(
            "\"content\":\"12\"",
            "\"content\":\"12\",\"tool_calls\":[{}]",
        ),
        base.replace("\"completion_tokens\":2", "\"completion_tokens\":17"),
        base.replace(
            "\"completion_tokens\":2",
            "\"completion_tokens\":2,\"completion_tokens\":2",
        ),
        base.replace("\"prompt_tokens\":20", "\"prompt_tokens\":2048"),
        format!("{base}{{}}"),
    ] {
        assert!(decode_inference(&model(1), &params, bad.as_bytes()).is_err());
    }
    let t = task(2, 1);
    let (params, req) = encode_inference(&model(2), &t, &input).unwrap();
    assert_eq!(req.path(), "/api/chat");
    let r: serde_json::Value = serde_json::from_slice(req.body()).unwrap();
    assert_eq!(r["stream"], true);
    assert_eq!(r["options"]["num_predict"], 16);
    let raw=br#"{"model":"fixture-ollama","done":false,"message":{"role":"assistant","content":"1"}}
{"model":"fixture-ollama","done":true,"message":{"role":"assistant","content":"2"},"done_reason":"length","prompt_eval_count":20,"eval_count":2,"eval_duration":50000000}
"#;
    let out = decode_inference(&model(2), &params, raw).unwrap();
    assert_eq!(out.status(), ai::ResultStatus::Partial);
    assert_eq!(out.decode_duration_ns(), Some(50_000_000));
    let base = std::str::from_utf8(raw).unwrap();
    for bad in [
        base.lines().next().unwrap().to_string(),
        format!("{base}{base}"),
        base.replace("fixture-ollama", "other"),
        base.replace("\"eval_count\":2", "\"eval_count\":2,\"eval_count\":2"),
        base.replace("\"content\":\"2\"", "\"content\":\"2\",\"tool_calls\":[{}]"),
    ] {
        assert!(decode_inference(&model(2), &params, bad.as_bytes()).is_err());
    }
    // WebLLM cannot be advertised/used merely because an ID is declared.
    let mut d = model(1).descriptor().clone();
    d.declaration.runtime = Some(ai::LabelField::Runtime.commitment("webllm").unwrap());
    let web = ModelBinding::new(
        d,
        "fixture-qwen".into(),
        RuntimeKind::WebLlm,
        "v1".into(),
        "q4".into(),
        "fixture-runtime;sha256:abababababababababababababababababababababababababababababababab"
            .into(),
    )
    .unwrap();
    let mut t = task(1, 1);
    t.requirement.profile = web.reference().unwrap();
    assert!(matches!(
        encode_inference(&web, &t, &input),
        Err(Error::Unsupported)
    ));
}

#[test]
fn overlapping_ai_alias_waits_for_authenticated_worker_receipt() {
    let temp = Temp::new();
    let mut h = Harness::new(&temp.0);
    let e = h.dispatch(1, 1);
    let c = e.correlation();
    let mut gate = h.gate(&e);
    let mut inputs = Inputs::default();
    assert!(matches!(
        h.worker
            .invoke(&e.as_assignment(), &mut gate, &mut inputs)
            .unwrap(),
        Invocation::Started(_)
    ));
    // Cancellation alone retains the worker hold. Only positive original
    // process evidence fixture can sign; real Grid consumes exact signatures.
    h.worker.cancel(&c, &mut Control(true)).unwrap();
    let mut stop = Stop {
        n: 1,
        positive: true,
        c: c.clone(),
        terminal: TerminalState::Cancelled,
        result: None,
        signs: 0,
    };
    let ack = h.worker.terminal_ack(&c, &mut stop).unwrap();
    let receipt = h.ack_grid(&e, &ack);
    let proof = ReleaseProof::Ack(ack.ack);
    assert!(h.worker.status(&c).unwrap().receipt.is_none());
    let e2 = h.dispatch(2, 2);
    let mut gate2 = h.gate(&e2);
    let before = h.state();
    assert_eq!(
        h.worker
            .invoke(&e2.as_assignment(), &mut gate2, &mut inputs),
        Err(Error::Busy)
    );
    assert_eq!(h.runtime.starts.get(), 1);
    assert_eq!(h.state(), before);
    let mut r = ReceiptGate {
        proof: proof.clone(),
        receipt: receipt.clone(),
        allow: true,
    };
    h.worker.settle(&proof, &receipt, &mut r).unwrap();
    assert!(h
        .worker
        .invoke(&e2.as_assignment(), &mut gate2, &mut inputs)
        .is_err());
    assert_eq!(h.runtime.starts.get(), 1);
}
