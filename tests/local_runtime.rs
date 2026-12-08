//! Harmless synthetic no-listener fixtures. Real private file fsync/rename,
//! readback and an optional /usr/bin/true child; no model, real stop proof,
//! production custody/authority or inference.
use loxi_ai_worker::{
    ai, core::*, local as l, DecodedText, Error, InferenceRequest, InputBundle, ModelBinding,
    ModelEvidence, Result, RuntimeKind,
};
use serde_json::json;
use std::{
    cell::RefCell,
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Child, Command},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

const START: l::Clock = l::Clock {
    utc_ms: 10_000,
    monotonic_ms: 100,
};
const END: l::Clock = l::Clock {
    utc_ms: 10_010,
    monotonic_ms: 110,
};
const DEADLINE: u64 = 10_500;
const MONO_DEADLINE: u64 = 600;
const TEXT: &str = "synthetic result";
fn d(n: u8) -> Digest {
    Digest([n; 32])
}
fn model() -> l::LocalModel {
    let label = |f, s| Some(ai::LabelField::commitment(f, s).unwrap());
    let runtime =
        "fixture-runtime;sha256:abababababababababababababababababababababababababababababababab";
    let p = ai::ProfileDescriptor {
        declaration: ai::ModelDeclaration {
            selector: label(ai::LabelField::Selector, "fixture-qwen"),
            artifact: Some(d(31)),
            version: label(ai::LabelField::Version, "v1"),
            quantization: label(ai::LabelField::Quantization, "q4"),
            runtime: label(ai::LabelField::Runtime, "llama.cpp"),
            runtime_version: label(ai::LabelField::RuntimeVersion, runtime),
            context_tokens: Some(2048),
            input_modalities: Some(List(vec![ai::Modality::Text])),
            output_modalities: Some(List(vec![ai::Modality::Text])),
            operations: Some(List(vec![ai::Operation::Llm])),
            ..Default::default()
        },
    };
    l::LocalModel::new(
        ModelBinding::new(
            p,
            "fixture-qwen".into(),
            RuntimeKind::LlamaCpp,
            "v1".into(),
            "q4".into(),
            runtime.into(),
        )
        .unwrap(),
        d(32),
    )
    .unwrap()
}
fn params() -> ai::TaskParameters {
    ai::TaskParameters {
        objective: ai::Instruction::new("Synthetic bounded task").unwrap(),
        expected_result: Some(ai::Instruction::new("Synthetic text").unwrap()),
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
fn payload(n: u8, bytes: &[u8]) -> PayloadRef {
    ai::PayloadFormat::TextPlain
        .reference(d(n), ai::content_digest(bytes), bytes.len() as u64)
        .unwrap()
}
fn selection() -> l::Selection {
    l::Selection {
        slot: d(1),
        invocation: d(2),
        mission: "fixture-mission".into(),
        session: d(3),
        task_id: "task-1".into(),
        effect_sequence: 7,
        local_alias: "local-fixture".into(),
        deadline_ms: DEADLINE,
        monotonic_deadline_ms: MONO_DEADLINE,
        task: TaskRequest {
            key: IdempotencyKey {
                domain: Name::new("ai").unwrap(),
                owner: Owner {
                    authority: AuthorityId([4; 16]),
                    kind: OwnerKind::Client,
                    subject: OwnerId([5; 16]),
                },
                request: RequestId([6; 16]),
            },
            requirement: Requirement {
                operation: ai::Operation::Llm.qualified(),
                profile: model().binding().reference().unwrap(),
                required: params().required_ids().unwrap(),
                affinities: List(vec![]),
                resources: ResourceBounds {
                    minimum: List(vec![ResourceAmount {
                        kind: ResourceKind::Cpu,
                        unit: Unit::Millicores,
                        amount: 1000,
                    }]),
                },
                inputs: List(vec![payload(7, b"fixture context")]),
                parameters: Some(params().reference(d(8)).unwrap()),
                window: Validity {
                    issued_ms: START.utc_ms - 10,
                    expires_ms: DEADLINE,
                },
                policy: ExecutionPolicy {
                    retry: RetryPolicy::Never,
                    payment: PaymentPolicy::FreeOnly,
                    max_runtime_ms: 500,
                },
            },
        },
    }
}
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        loop {
            let p = std::env::temp_dir().join(format!(
                "loxi-b2-fixture-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::DirBuilder::new().mode(0o700).create(&p) {
                Ok(()) => return Self(p),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("{e}"),
            }
        }
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn private(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}
fn sync_dir(p: &Path) -> Result<()> {
    File::open(p)?.sync_all()?;
    Ok(())
}
// Fixture-only private commitment of exact record; not a production storage
// format or a second canonical wire. Canonical nested types use pinned codecs.
fn snapshot(r: &l::Record) -> Vec<u8> {
    let mut b = Vec::new();
    fn field(b: &mut Vec<u8>, x: &[u8]) {
        b.extend((x.len() as u64).to_be_bytes());
        b.extend(x);
    }
    let i = &r.intent;
    let s = &i.selection;
    field(&mut b, &r.revision.to_be_bytes());
    field(&mut b, format!("{:?}", r.phase).as_bytes());
    for x in [
        s.slot,
        s.invocation,
        s.session,
        i.runtime_fingerprint,
        i.tokenizer,
        i.task_digest,
        i.request_digest,
    ] {
        field(&mut b, &x.0);
    }
    for x in [&s.mission, &s.task_id, &s.local_alias] {
        field(&mut b, x.as_bytes());
    }
    for n in [
        u64::from(s.effect_sequence),
        s.deadline_ms,
        s.monotonic_deadline_ms,
        i.prompt_tokens,
        i.prepared_at.utc_ms,
        i.prepared_at.monotonic_ms,
    ] {
        field(&mut b, &n.to_be_bytes());
    }
    field(&mut b, &encode(&s.task).unwrap());
    field(&mut b, &encode(&i.identity).unwrap());
    fn handoff(b: &mut Vec<u8>, h: &l::Handoff) {
        for x in [
            h.invocation,
            h.slot,
            h.task_digest,
            h.request_digest,
            h.process_binding,
        ] {
            field(b, &x.0);
        }
    }
    fn proof(b: &mut Vec<u8>, p: &l::StopProof) {
        handoff(b, &p.handoff);
        field(b, &p.terminal_digest.0);
        field(b, &p.evidence.0);
    }
    if let Some(h) = &r.handoff {
        field(&mut b, b"handoff");
        handoff(&mut b, h);
    }
    if let Some(p) = &r.stage {
        field(&mut b, b"stage");
        proof(&mut b, &p.stop);
        field(&mut b, &ai::encode(&p.report).unwrap());
        field(&mut b, &encode(&p.report_ref).unwrap());
        for n in [
            p.prompt_tokens,
            p.output_tokens,
            p.ended.utc_ms,
            p.ended.monotonic_ms,
        ] {
            field(&mut b, &n.to_be_bytes());
        }
    }
    if let Some(p) = &r.disposition {
        field(&mut b, b"disposition");
        proof(&mut b, &p.stop);
        field(&mut b, &encode(&p.output_ref).unwrap());
        field(&mut b, &encode(&p.report_ref).unwrap());
        field(&mut b, &p.evidence.0);
    }
    b
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    None,
    DenyStart,
    OmitStart,
    SwallowStart,
    WrongModel,
    WrongTokenizer,
    WrongTokenDigest,
    WrongTokenCount,
    CorruptInput,
    ClaimAmbiguous,
    OmitGuard,
    ExpireEdge,
    LaunchAmbiguous,
    WrongHandoff,
    DenyCollect,
    Pending,
    WrongTerminal,
    WrongTerminalModel,
    WrongUsage,
    UnknownFinish,
    PartialWrongCount,
    Partial,
    DenyStop,
    WrongStop,
    WrongOutputRef,
    WrongReportRef,
    DenyStage,
    OmitStage,
    StageCorrupt,
    StageLost,
    WrongDisposition,
    DenyDisclosure,
    ExpireStage,
    CancelDenied,
    CancelExpired,
    AfterGuard,
    LostFinish,
}
struct World {
    root: PathBuf,
    record: Option<l::Record>,
    now: l::Clock,
    fault: Fault,
    guard: bool,
    reads: usize,
    launches: usize,
    terminals: usize,
    stops: usize,
    stages: usize,
    signals: usize,
    disclosures: usize,
    actual_child: bool,
    child: Option<Child>,
    terminal_raw: Option<Vec<u8>>,
}
impl World {
    fn new(t: &Temp) -> Self {
        Self {
            root: t.0.clone(),
            record: None,
            now: START,
            fault: Fault::None,
            guard: false,
            reads: 0,
            launches: 0,
            terminals: 0,
            stops: 0,
            stages: 0,
            signals: 0,
            disclosures: 0,
            actual_child: false,
            child: None,
            terminal_raw: None,
        }
    }
    fn check(&self, r: &l::Record) -> Result<()> {
        if self.record.as_ref() != Some(r)
            || fs::read(self.root.join("slot")).ok().as_deref() != Some(&snapshot(r))
        {
            return Err(Error::Corrupt);
        }
        Ok(())
    }
}
type Shared = Rc<RefCell<World>>;
struct Custody(Shared);
impl l::Custody for Custody {
    fn claim(&mut self, r: &l::Record) -> Result<()> {
        let mut w = self.0.borrow_mut();
        if w.record.is_some() || w.root.join("slot").exists() {
            return Err(Error::Busy);
        }
        assert_eq!(r.phase, l::Phase::Issued);
        assert_eq!(r.revision, 1);
        private(&w.root.join("slot"), &snapshot(r))?;
        sync_dir(&w.root)?;
        w.record = Some(r.clone());
        w.check(r)?;
        if w.fault == Fault::ClaimAmbiguous {
            return Err(Error::Uncertain);
        }
        Ok(())
    }
    fn replace(&mut self, expected: &l::Record, next: &l::Record) -> Result<()> {
        let mut w = self.0.borrow_mut();
        assert!(!w.guard);
        w.check(expected)?;
        assert!(expected.intent == next.intent);
        assert_eq!(next.revision, expected.revision + 1);
        private(&w.root.join("slot.tmp"), &snapshot(next))?;
        fs::rename(w.root.join("slot.tmp"), w.root.join("slot"))?;
        sync_dir(&w.root)?;
        w.record = Some(next.clone());
        w.check(next)?;
        if w.fault == Fault::LostFinish && next.phase == l::Phase::Finished {
            return Err(Error::Uncertain);
        }
        Ok(())
    }
    fn with_current(&mut self, r: &l::Record, op: impl FnOnce() -> Result<()>) -> Result<()> {
        {
            let mut w = self.0.borrow_mut();
            w.check(r)?;
            assert!(!w.guard);
            if w.fault == Fault::OmitGuard {
                return Ok(());
            }
            w.guard = true;
        }
        let result = op();
        let mut w = self.0.borrow_mut();
        w.guard = false;
        w.check(r)?;
        if w.fault == Fault::AfterGuard {
            return Err(Error::Uncertain);
        }
        result
    }
}
struct Gate(Shared);
struct Access(Shared);
impl l::Authority for Gate {
    fn with_start(
        &mut self,
        s: &l::Selection,
        m: &l::LocalModel,
        op: impl FnOnce(&mut dyn l::StartAccess) -> Result<()>,
    ) -> Result<()> {
        assert!(s == &selection() || s.invocation == d(99));
        assert!(m.binding().reference() == model().binding().reference());
        match self.0.borrow().fault {
            Fault::DenyStart => return Err(Error::Unauthorized),
            Fault::OmitStart => return Ok(()),
            _ => {}
        }
        let r = op(&mut Access(self.0.clone()));
        if self.0.borrow().fault == Fault::SwallowStart {
            return Ok(());
        }
        r
    }
    fn with_collect(
        &mut self,
        r: &l::Record,
        op: impl FnOnce(&mut dyn l::CollectAccess) -> Result<()>,
    ) -> Result<()> {
        {
            let w = self.0.borrow();
            assert!(w.guard);
            w.check(r)?;
            assert_eq!(r.phase, l::Phase::Collecting);
            if w.fault == Fault::DenyCollect {
                return Err(Error::Unauthorized);
            }
        }
        op(&mut Access(self.0.clone()))
    }
    fn with_stage(
        &mut self,
        r: &l::Record,
        op: impl FnOnce(&mut dyn l::StageAccess) -> Result<()>,
    ) -> Result<()> {
        {
            let w = self.0.borrow();
            assert!(w.guard);
            w.check(r)?;
            assert_eq!(r.phase, l::Phase::Staging);
            if w.fault == Fault::DenyStage {
                return Err(Error::Unauthorized);
            }
            if w.fault == Fault::OmitStage {
                return Ok(());
            }
        }
        op(&mut Access(self.0.clone()))
    }
    fn with_disclosure(
        &mut self,
        r: &l::Record,
        op: impl FnOnce(l::Clock) -> Result<()>,
    ) -> Result<()> {
        let now = {
            let mut w = self.0.borrow_mut();
            assert!(w.guard);
            w.check(r)?;
            assert_eq!(r.phase, l::Phase::Finished);
            assert!(r.disposition.is_some());
            if w.fault == Fault::DenyDisclosure {
                return Err(Error::Unauthorized);
            }
            w.disclosures += 1;
            w.now
        };
        op(now)
    }
    fn with_control(
        &mut self,
        r: &l::Record,
        op: impl FnOnce(l::ControlAuthorization) -> Result<()>,
    ) -> Result<()> {
        let grant = {
            let w = self.0.borrow();
            assert!(w.guard);
            w.check(r)?;
            assert_eq!(r.phase, l::Phase::CancelIssued);
            if w.fault == Fault::CancelDenied {
                return Err(Error::Unauthorized);
            }
            l::ControlAuthorization {
                now: w.now,
                expires: if w.fault == Fault::CancelExpired {
                    w.now
                } else {
                    l::Clock {
                        utc_ms: w.now.utc_ms + 10,
                        monotonic_ms: w.now.monotonic_ms + 10,
                    }
                },
            }
        };
        op(grant)
    }
}
impl l::StartAccess for Access {
    fn now(&mut self) -> Result<l::Clock> {
        Ok(self.0.borrow().now)
    }
    fn inputs(&mut self, _: &l::Selection) -> Result<InputBundle> {
        let mut w = self.0.borrow_mut();
        w.reads += 1;
        Ok(InputBundle {
            parameters: ai::encode(&params())?,
            inputs: vec![if w.fault == Fault::CorruptInput {
                b"wrong".to_vec()
            } else {
                b"fixture context".to_vec()
            }],
        })
    }
    fn tokenize(
        &mut self,
        _: &l::Selection,
        m: &l::LocalModel,
        _: &InputBundle,
        request: &InferenceRequest,
    ) -> Result<l::TokenEvidence> {
        let f = self.0.borrow().fault;
        Ok(l::TokenEvidence {
            tokenizer: if f == Fault::WrongTokenizer {
                d(99)
            } else {
                m.tokenizer()
            },
            request_digest: if f == Fault::WrongTokenDigest {
                d(99)
            } else {
                ai::content_digest(request.body())
            },
            prompt_tokens: if f == Fault::WrongTokenCount {
                2048
            } else {
                20
            },
        })
    }
    fn authorize_launch(&mut self, i: &l::Intent) -> Result<l::Clock> {
        let w = self.0.borrow();
        assert!(w.guard);
        assert!(w.record.as_ref().unwrap().intent == *i);
        Ok(if w.fault == Fault::ExpireEdge {
            l::Clock {
                utc_ms: DEADLINE,
                monotonic_ms: MONO_DEADLINE,
            }
        } else {
            w.now
        })
    }
}
impl l::CollectAccess for Access {
    fn now(&mut self) -> Result<l::Clock> {
        Ok(self.0.borrow().now)
    }
    fn authenticate_terminal(&mut self, i: &l::Intent, t: &l::Terminal) -> Result<()> {
        let w = self.0.borrow();
        assert!(w.guard);
        assert_eq!(t.handoff.invocation, i.selection.invocation);
        Ok(()) // explicit fixture, not real source or actual tokenizer evidence.
    }
    fn authorize_output(&mut self, _: &l::Intent, t: &DecodedText) -> Result<PayloadRef> {
        Ok(payload(
            if self.0.borrow().fault == Fault::WrongOutputRef {
                7
            } else {
                41
            },
            t.text().as_bytes(),
        ))
    }
    fn authorize_report(&mut self, _: &l::Intent, r: &ai::ResultReport) -> Result<PayloadRef> {
        let mut reference = r.reference(d(42))?;
        if self.0.borrow().fault == Fault::WrongReportRef {
            reference.content = d(99);
        }
        Ok(reference)
    }
}
impl l::StageAccess for Access {
    fn now(&mut self) -> Result<l::Clock> {
        let w = self.0.borrow();
        Ok(if w.fault == Fault::ExpireStage {
            l::Clock {
                utc_ms: DEADLINE,
                monotonic_ms: MONO_DEADLINE,
            }
        } else {
            w.now
        })
    }
    fn stage(&mut self, r: &l::Record, output: &[u8], report: &[u8]) -> Result<l::StageReadback> {
        let mut w = self.0.borrow_mut();
        assert!(w.guard);
        w.check(r)?;
        w.stages += 1;
        let p = r.stage.as_ref().unwrap();
        assert!(ai::decode::<ai::ResultReport>(report)? == p.report);
        p.report.outputs.0[0].verify_bytes(output)?;
        let temp = w.root.join("stage.tmp");
        let final_path = w.root.join("stage");
        fs::DirBuilder::new().mode(0o700).create(&temp)?;
        private(
            &temp.join("output"),
            if w.fault == Fault::StageCorrupt {
                b"corrupt"
            } else {
                output
            },
        )?;
        private(&temp.join("report"), report)?;
        sync_dir(&temp)?;
        fs::rename(&temp, &final_path)?;
        sync_dir(&w.root)?;
        if w.fault == Fault::StageLost {
            return Err(Error::Uncertain);
        }
        Ok(l::StageReadback {
            handoff: p.stop.handoff.clone(),
            output_ref: p.report.outputs.0[0].payload.clone(),
            output: fs::read(final_path.join("output"))?,
            report_ref: p.report_ref.clone(),
            report_frame: fs::read(final_path.join("report"))?,
        })
    }
    fn authorize_result(&mut self, _: &l::Record, _: &l::StageReadback) -> Result<l::Clock> {
        Ok(self.0.borrow().now)
    }
}
struct Runtime(Shared);
impl l::Runtime for Runtime {
    fn verify_model(&mut self, m: &l::LocalModel) -> Result<l::LocalModelEvidence> {
        let mut identity = m.binding().descriptor().identity()?;
        if self.0.borrow().fault == Fault::WrongModel {
            identity.artifact = d(99);
        }
        Ok(l::LocalModelEvidence {
            model: ModelEvidence {
                identity,
                runtime: RuntimeKind::LlamaCpp,
                runtime_fingerprint: m.binding().runtime_fingerprint(),
                configured_context_tokens: m.binding().context_tokens(),
            },
            tokenizer: m.tokenizer(),
        })
    }
    fn launch(&mut self, launch: l::Launch<'_>) -> Result<l::Handoff> {
        let mut w = self.0.borrow_mut();
        assert!(w.guard);
        let r = w.record.as_ref().unwrap();
        assert_eq!(r.phase, l::Phase::Issued);
        assert!(r.intent == *launch.intent);
        w.check(r)?;
        let body: serde_json::Value = serde_json::from_slice(launch.inference.body()).unwrap();
        assert_eq!(body["model"], "fixture-qwen");
        assert_eq!(body["stream"], false);
        assert!(!launch
            .inference
            .body()
            .windows(b"fixture-mission".len())
            .any(|b| b == b"fixture-mission"));
        assert!(body.get("tools").is_none());
        assert_eq!(
            ai::content_digest(launch.inference.body()),
            launch.intent.request_digest
        );
        w.launches += 1;
        if w.actual_child {
            w.child = Some(Command::new("/usr/bin/true").spawn()?);
        }
        if w.fault == Fault::LaunchAmbiguous {
            return Err(Error::Uncertain);
        }
        let i = launch.intent;
        Ok(l::Handoff {
            invocation: if w.fault == Fault::WrongHandoff {
                d(99)
            } else {
                i.selection.invocation
            },
            slot: i.selection.slot,
            task_digest: i.task_digest,
            request_digest: i.request_digest,
            process_binding: d(51),
        })
    }
    fn terminal(
        &mut self,
        _: &l::Intent,
        h: &l::Handoff,
        max: usize,
    ) -> Result<Option<l::Terminal>> {
        let mut w = self.0.borrow_mut();
        assert!(w.guard);
        assert_eq!(max, loxi_ai_worker::MAX_RUNTIME_FRAME);
        w.terminals += 1;
        if w.fault == Fault::Pending {
            return Ok(None);
        }
        let mut handoff = h.clone();
        if w.fault == Fault::WrongTerminal {
            handoff.process_binding = d(99);
        }
        let finish = match w.fault {
            Fault::UnknownFinish => "tool_calls",
            Fault::Partial | Fault::PartialWrongCount => "length",
            _ => "stop",
        };
        let body = json!({"id":"fixture","object":"chat.completion","model":if w.fault==Fault::WrongTerminalModel{"other"}else{"fixture-qwen"},
            "choices":[{"index":0,"message":{"role":"assistant","content":TEXT},"finish_reason":finish}],
            "usage":{"prompt_tokens":if w.fault==Fault::WrongUsage{21}else{20},"completion_tokens":if w.fault==Fault::Partial{16}else{2}}});
        Ok(Some(l::Terminal {
            handoff,
            response: w
                .terminal_raw
                .clone()
                .unwrap_or_else(|| serde_json::to_vec(&body).unwrap()),
            started: START,
            ended: END,
        }))
    }
    fn cancel(&mut self, i: &l::Intent, h: Option<&l::Handoff>) -> Result<()> {
        let mut w = self.0.borrow_mut();
        assert!(w.guard);
        assert_eq!(i.selection.invocation, d(2));
        assert!(h == w.record.as_ref().unwrap().handoff.as_ref());
        w.signals += 1;
        Ok(())
    }
}
struct Stop(Shared);
impl l::StopAuthority for Stop {
    fn stopped(
        &mut self,
        _: &l::Intent,
        h: &l::Handoff,
        terminal_digest: Digest,
    ) -> Result<l::StopProof> {
        let mut w = self.0.borrow_mut();
        assert!(w.guard);
        w.stops += 1;
        if w.fault == Fault::DenyStop {
            return Err(Error::Unauthorized);
        }
        Ok(l::StopProof {
            handoff: h.clone(),
            terminal_digest: if w.fault == Fault::WrongStop {
                d(99)
            } else {
                terminal_digest
            },
            evidence: d(52),
        })
    }
    fn verify_disposition(
        &mut self,
        _: &l::Intent,
        p: &l::StagePlan,
        r: &l::StageReadback,
    ) -> Result<l::DispositionProof> {
        let w = self.0.borrow();
        assert!(w.guard);
        assert_eq!(fs::read(w.root.join("stage/output"))?, r.output);
        assert_eq!(fs::read(w.root.join("stage/report"))?, r.report_frame);
        Ok(l::DispositionProof {
            stop: p.stop.clone(),
            output_ref: r.output_ref.clone(),
            report_ref: r.report_ref.clone(),
            evidence: if w.fault == Fault::WrongDisposition {
                d(0)
            } else {
                d(53)
            },
        })
    }
}
type Worker = l::LocalWorker<Custody, Gate, Runtime, Stop>;
fn worker(w: &Shared, s: l::Selection) -> Worker {
    l::LocalWorker::new(
        Custody(w.clone()),
        Gate(w.clone()),
        Runtime(w.clone()),
        Stop(w.clone()),
        model(),
        s,
    )
    .unwrap()
}
fn setup() -> (Temp, Shared, Worker) {
    let t = Temp::new();
    let w = Rc::new(RefCell::new(World::new(&t)));
    let a = worker(&w, selection());
    (t, w, a)
}
fn assert_retained(w: &Shared) {
    let r = w.borrow();
    let record = r.record.as_ref().unwrap();
    r.check(record).unwrap();
    drop(r);
    let mut other = worker(w, selection());
    assert!(other.start().is_err());
    assert!(other.cancel().is_err());
    let mut s = selection();
    s.invocation = d(99);
    s.local_alias = "another-alias".into();
    let mut other = worker(w, s);
    assert!(other.start().is_err());
    assert!(other.cancel().is_err());
}
#[test]
fn b2_durable_launch_exact_canonical_stage_and_partial() {
    for fault in [Fault::None, Fault::Partial] {
        let (_t, w, mut a) = setup();
        a.start().unwrap();
        assert!(a.start().is_err());
        {
            let mut r = w.borrow_mut();
            r.now = END;
            r.fault = fault;
        }
        let result = a.collect().unwrap();
        assert_eq!(result.evidence, d(53));
        assert!(result.selection == selection());
        assert_eq!(
            result.report.status,
            if fault == Fault::Partial {
                ai::ResultStatus::Partial
            } else {
                ai::ResultStatus::Completed
            }
        );
        assert!(result.report_ref == result.report.reference(result.report_ref.id).unwrap());
        assert!(a.collect().is_err());
        assert!(a.cancel().is_err());
        {
            let r = w.borrow();
            assert_eq!(r.record.as_ref().unwrap().phase, l::Phase::Finished);
            assert_eq!(r.launches, 1);
            assert_eq!(r.terminals, 1);
            assert_eq!(r.stops, 1);
            assert_eq!(r.stages, 1);
            assert_eq!(r.disclosures, 1);
            assert_eq!(
                fs::read(r.root.join("stage/output")).unwrap(),
                TEXT.as_bytes()
            );
            assert_eq!(
                fs::read(r.root.join("stage/report")).unwrap(),
                ai::encode(&result.report).unwrap()
            );
        }
        w.borrow_mut().fault = Fault::None;
        assert_retained(&w);
    }
}
#[test]
fn b2_no_launch_without_exact_current_authority_model_tokens_and_custody() {
    for f in [
        Fault::DenyStart,
        Fault::OmitStart,
        Fault::WrongModel,
        Fault::WrongTokenizer,
        Fault::WrongTokenDigest,
        Fault::WrongTokenCount,
        Fault::CorruptInput,
        Fault::ClaimAmbiguous,
        Fault::OmitGuard,
        Fault::ExpireEdge,
    ] {
        let (_t, w, mut a) = setup();
        w.borrow_mut().fault = f;
        assert!(a.start().is_err(), "{f:?}");
        assert!(a.start().is_err());
        assert!(a.collect().is_err());
        assert_eq!(w.borrow().launches, 0);
        if matches!(
            f,
            Fault::ClaimAmbiguous | Fault::OmitGuard | Fault::ExpireEdge
        ) {
            assert!(w.borrow().record.is_some());
            w.borrow_mut().fault = Fault::None;
            assert_retained(&w);
        } else {
            assert!(w.borrow().record.is_none());
        }
    }
}
#[test]
fn b2_ambiguous_launch_no_replay_and_separate_original_control() {
    for f in [
        Fault::LaunchAmbiguous,
        Fault::WrongHandoff,
        Fault::AfterGuard,
    ] {
        let (_t, w, mut a) = setup();
        w.borrow_mut().fault = f;
        assert!(a.start().is_err());
        assert!(a.start().is_err());
        assert!(a.collect().is_err());
        assert_eq!(w.borrow().launches, 1);
        {
            let mut r = w.borrow_mut();
            r.fault = Fault::None;
            r.now = l::Clock {
                utc_ms: DEADLINE + 1,
                monotonic_ms: MONO_DEADLINE + 1,
            };
        }
        a.cancel().unwrap();
        assert!(a.cancel().is_err());
        assert_eq!(w.borrow().signals, 1);
        assert_eq!(
            w.borrow().record.as_ref().unwrap().phase,
            l::Phase::CancelIssued
        );
        assert_retained(&w);
    }
}
#[test]
fn b2_terminal_or_stop_mismatch_never_stages_or_reopens() {
    for f in [
        Fault::DenyCollect,
        Fault::Pending,
        Fault::WrongTerminal,
        Fault::WrongTerminalModel,
        Fault::WrongUsage,
        Fault::UnknownFinish,
        Fault::PartialWrongCount,
        Fault::DenyStop,
        Fault::WrongStop,
        Fault::WrongOutputRef,
        Fault::WrongReportRef,
    ] {
        let (_t, w, mut a) = setup();
        a.start().unwrap();
        {
            let mut r = w.borrow_mut();
            r.now = END;
            r.fault = f;
        }
        assert!(a.collect().is_err(), "{f:?}");
        assert!(a.collect().is_err());
        assert!(a.start().is_err());
        {
            let r = w.borrow();
            assert_eq!(r.launches, 1);
            assert_eq!(r.stages, 0);
            assert_eq!(r.disclosures, 0);
            assert_eq!(r.record.as_ref().unwrap().phase, l::Phase::Collecting);
        }
        w.borrow_mut().fault = Fault::None;
        assert_retained(&w);
    }
}
#[test]
fn b2_stage_failure_corruption_and_lost_commit_never_disclose() {
    for f in [
        Fault::DenyStage,
        Fault::OmitStage,
        Fault::StageCorrupt,
        Fault::StageLost,
        Fault::WrongDisposition,
        Fault::DenyDisclosure,
        Fault::ExpireStage,
        Fault::LostFinish,
    ] {
        let (_t, w, mut a) = setup();
        a.start().unwrap();
        {
            let mut r = w.borrow_mut();
            r.now = END;
            r.fault = f;
        }
        assert!(a.collect().is_err(), "{f:?}");
        assert!(a.collect().is_err());
        assert!(a.start().is_err());
        {
            let r = w.borrow();
            assert_eq!(r.disclosures, 0);
            assert_eq!(
                r.record.as_ref().unwrap().phase,
                if matches!(f, Fault::DenyDisclosure | Fault::LostFinish) {
                    l::Phase::Finished
                } else {
                    l::Phase::Staging
                }
            );
            assert!(r.record.as_ref().unwrap().stage.is_some());
            assert!(r.stages <= 1);
        }
        w.borrow_mut().fault = Fault::None;
        assert_retained(&w);
    }
}
#[test]
fn b2_expired_or_cancelled_cannot_read_and_control_is_independent() {
    for f in [Fault::None, Fault::CancelDenied, Fault::CancelExpired] {
        let (_t, w, mut a) = setup();
        a.start().unwrap();
        {
            let mut r = w.borrow_mut();
            r.now = l::Clock {
                utc_ms: DEADLINE,
                monotonic_ms: MONO_DEADLINE,
            };
            r.fault = f;
        }
        assert!(a.collect().is_err());
        assert_eq!(w.borrow().terminals, 0);
        assert_eq!(a.cancel().is_ok(), f == Fault::None);
        assert!(a.cancel().is_err());
        assert!(a.collect().is_err());
        assert_eq!(w.borrow().signals, usize::from(f == Fault::None));
        w.borrow_mut().fault = Fault::None;
        assert_retained(&w);
    }
}
#[test]
fn b2_child_exit_is_not_independent_stop_proof() {
    let (_t, w, mut a) = setup();
    w.borrow_mut().actual_child = true;
    a.start().unwrap();
    // Wait only in test code, outside every execution/collection gate.
    assert!(w
        .borrow_mut()
        .child
        .take()
        .unwrap()
        .wait()
        .unwrap()
        .success());
    {
        let mut r = w.borrow_mut();
        r.now = END;
        r.fault = Fault::DenyStop;
    }
    assert!(a.collect().is_err());
    assert_eq!(w.borrow().stages, 0);
    assert_eq!(w.borrow().stops, 1);
    w.borrow_mut().fault = Fault::None;
    assert_retained(&w);
}
#[test]
fn b2_missing_or_corrupt_durable_record_blocks_collection_and_control() {
    let (_t, w, mut a) = setup();
    a.start().unwrap();
    let path = w.borrow().root.join("slot");
    fs::write(path, b"corrupt fixture").unwrap();
    w.borrow_mut().now = END;
    assert!(a.collect().is_err());
    assert!(a.cancel().is_err());
    assert!(a.collect().is_err());
    assert_eq!(w.borrow().terminals, 0);
    assert_eq!(w.borrow().signals, 0);
    assert!(worker(&w, selection()).start().is_err());
}
#[test]
fn b2_unavailable_runtime_and_invalid_selection_do_not_claim() {
    let (_t, w, _) = setup();
    let mut a = l::LocalWorker::new(
        Custody(w.clone()),
        Gate(w.clone()),
        l::UnavailableRuntime,
        Stop(w.clone()),
        model(),
        selection(),
    )
    .unwrap();
    assert_eq!(a.start().err(), Some(Error::Unsupported));
    assert!(w.borrow().record.is_none());
    assert_eq!(w.borrow().reads, 0);
    for case in 0..4 {
        let mut s = selection();
        match case {
            0 => s.invocation = d(0),
            1 => s.deadline_ms = DEADLINE + 1,
            2 => s.task.requirement.policy.retry = RetryPolicy::ExplicitNewRequest,
            _ => s.task.requirement.profile.identity = d(99),
        }
        assert!(l::LocalWorker::new(
            Custody(w.clone()),
            Gate(w.clone()),
            Runtime(w.clone()),
            Stop(w.clone()),
            model(),
            s
        )
        .is_err());
    }
}

// Synthetic raw frames, deliberately not round-tripped through Value:
// repeated keys and explicit nulls must reach the B2 validator unchanged.
const R2_TERMINAL: &str = r#"{"id":"fixture","object":"chat.completion","model":"fixture-qwen","choices":[{"index":0,"message":{"role":"assistant","content":"synthetic result"},"finish_reason":"stop"}],"usage":{"prompt_tokens":20,"completion_tokens":2}}"#;

fn assert_r2_invalid(raw: String) {
    let (_t, w, mut a) = setup();
    a.start().unwrap();
    {
        let mut r = w.borrow_mut();
        r.now = END;
        r.terminal_raw = Some(raw.into_bytes());
    }
    assert_eq!(a.collect().err(), Some(Error::Invalid));
    assert!(a.collect().is_err());
    assert!(a.start().is_err());
    {
        let r = w.borrow();
        let record = r.record.as_ref().unwrap();
        assert_eq!(record.phase, l::Phase::Collecting);
        assert!(record.stage.is_none() && record.disposition.is_none());
        r.check(record).unwrap();
        assert_eq!(r.launches, 1);
        assert_eq!(r.terminals, 1);
        assert_eq!(r.stops, 0);
        assert_eq!(r.stages, 0);
        assert_eq!(r.disclosures, 0);
        assert!(!r.root.join("stage").exists());
    }
    assert_retained(&w);
}

#[test]
fn b2_r2_mixed_delta_never_stages() {
    assert_r2_invalid(R2_TERMINAL.replace(
        r#""index":0"#,
        r#""index":0,"delta":{"content":"unfinished"}"#,
    ));
}

#[test]
fn b2_r2_null_delta_never_stages() {
    assert_r2_invalid(R2_TERMINAL.replace(r#""index":0"#, r#""index":0,"delta":null"#));
}

#[test]
fn b2_r2_explicit_refusal_never_stages() {
    for refusal in [r#""refused""#, r#""""#, "false", "{}", "[]", "0"] {
        assert_r2_invalid(R2_TERMINAL.replace(
            r#""role":"assistant""#,
            &format!(r#""role":"assistant","refusal":{refusal}"#),
        ));
    }
}

#[test]
fn b2_r2_discriminator_duplicates_and_object_shapes() {
    for raw in [
        R2_TERMINAL.replace("chat.completion", "chat.completion.chunk"),
        R2_TERMINAL.replace(r#""object":"chat.completion","#, ""),
        R2_TERMINAL.replace(r#""object":"chat.completion""#, r#""object":null"#),
        R2_TERMINAL.replace(r#""object":"chat.completion""#, r#""object":1"#),
        R2_TERMINAL.replace(
            r#""object":"chat.completion""#,
            r#""object":"chat.completion.chunk","object":"chat.completion""#,
        ),
        R2_TERMINAL.replace(
            r#""object":"chat.completion""#,
            r#""object":"chat.completion","object":"chat.completion""#,
        ),
        R2_TERMINAL.replace(r#""index":0"#, r#""index":0,"index":0"#),
        R2_TERMINAL.replace(r#""index":0"#, r#""index":0,"delta":null,"delta":null"#),
        R2_TERMINAL.replace(
            r#""role":"assistant""#,
            r#""role":"assistant","refusal":null,"refusal":null"#,
        ),
        R2_TERMINAL.replace(
            r#""role":"assistant""#,
            r#""role":"assistant","refusal":"refused","refusal":null"#,
        ),
        R2_TERMINAL.replace(
            r#""role":"assistant""#,
            r#""role":"assistant","refusal":null,"refusal":"refused""#,
        ),
        R2_TERMINAL.replace(
            r#""role":"assistant""#,
            r#""role":"assistant","tool_calls":null,"tool_calls":null"#,
        ),
        R2_TERMINAL.replace(
            r#""content":"synthetic result""#,
            r#""content":"other","content":"synthetic result""#,
        ),
        R2_TERMINAL.replace(
            r#""finish_reason":"stop""#,
            r#""finish_reason":"length","finish_reason":"stop""#,
        ),
        R2_TERMINAL.replace(
            r#""prompt_tokens":20"#,
            r#""prompt_tokens":20,"prompt_tokens":20"#,
        ),
        R2_TERMINAL.replace(
            r#""model":"fixture-qwen""#,
            r#""model":"other","model":"fixture-qwen""#,
        ),
        R2_TERMINAL.replace(
            r#""id":"fixture""#,
            r#""id":"fixture","error":null,"error":null"#,
        ),
        R2_TERMINAL.replace(
            r#"{"role":"assistant","content":"synthetic result"}"#,
            r#"["assistant","synthetic result",null,null,null]"#,
        ),
        R2_TERMINAL.replace(r#"{"prompt_tokens":20,"completion_tokens":2}"#, "[20,2]"),
    ] {
        assert_r2_invalid(raw);
    }
}

#[test]
fn b2_r2_valid_complete_and_partial_keep_exact_raw_commitment() {
    for raw in [
        R2_TERMINAL.to_owned(),
        R2_TERMINAL.replace(
            r#""role":"assistant""#,
            r#""role":"assistant","refusal":null"#,
        ),
        R2_TERMINAL
            .replace(
                r#""id":"fixture""#,
                r#""id":"fixture","metadata":{"extra":true}"#,
            )
            .replace(
                r#""role":"assistant""#,
                r#""role":"assistant","refusal":null"#,
            )
            .replace(r#""finish_reason":"stop""#, r#""finish_reason":"length""#)
            .replace(r#""completion_tokens":2"#, r#""completion_tokens":16"#),
    ] {
        let (_t, w, mut a) = setup();
        a.start().unwrap();
        let exact = format!(" \n{raw}\n ").into_bytes();
        {
            let mut r = w.borrow_mut();
            r.now = END;
            r.terminal_raw = Some(exact.clone());
        }
        let result = a.collect().unwrap();
        let partial = raw.contains(r#""finish_reason":"length""#);
        assert_eq!(
            result.report.status,
            if partial {
                ai::ResultStatus::Partial
            } else {
                ai::ResultStatus::Completed
            }
        );
        assert!(a.collect().is_err());
        {
            let r = w.borrow();
            let record = r.record.as_ref().unwrap();
            assert_eq!(record.phase, l::Phase::Finished);
            assert_eq!(
                record.stage.as_ref().unwrap().stop.terminal_digest,
                ai::content_digest(&exact)
            );
            assert_eq!(
                (r.launches, r.terminals, r.stops, r.stages, r.disclosures),
                (1, 1, 1, 1, 1)
            );
        }
        assert_retained(&w);
    }
}
