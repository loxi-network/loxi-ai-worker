# LOXI-35 — AI Worker/runtime adapters V1

## 1. Ownership, scope and pins

Native Rust 1.88 library, no server, public endpoint, scheduler, provider
selection, retry, fallback, model pull, arbitrary tool execution, Coordinator,
UI/extension, fine-tuning, payments or deployment. Principal selects exactly
one authorized task/profile; Grid and Worker SDK own resource allocation,
durable claim/intent, cancel/Unknown and settlement. AI Worker only binds
domain data/model/runtime/results to those generic contracts. Core/AI
contracts/SDKs remain unchanged. No new wire/ID, no second invocation journal.

| Normal dependency | Commit | Tree |
|---|---|---|
| AI contracts (loxi-ai-coordinator) | acf91c612b6b4ba071bfb318111ee86d5c82497e | a65ed872f163ab9b85f9b918c6aa59c2200f3165 |
| Core | 9313bd761f96da1b609326ef77dedbc1bc24bbb5 | b1aa5a834e1fd338fe98ddc09c1f5070f3785fd0 |
| Worker SDK | 11aaf74d3437f41ca42972d66b5d5fbad6a7b5ec | aec6468c351098ea2eadcfda7cb33c145dffb16a |

Grid dev-only pin 8229b6ebf03c16cf772a9a118bfb1441cda19c6f, tree
e3d6c61fa0929efb95431af372bafddbcf7d57d8. AI Architect
6c23efeed9c08899cfd94a0d1b5b4c17653212fd, tree
ad5592871f7898bc14a45c46716c38f7d5ab63e6 read-only reference;
no normal or dev dependency needed. serde/serde_json bounded local runtime
codec, ed25519-dalek/getrandom tests only. No circular dependency. Lockfile
pins exact revisions and registry versions.

## 2. Host trust and model identity

All Rust traits/types here are **privileged host integration**, not
network DTOs or remotely configurable adapter constructors. No default
allowing production effects. Host must enforce physical exclusivity, one
canonical SDK journal per physical HostId+Grid across all aliases/domains,
authenticated trusted UTC/monotonic clock and revocation, durable supervisor
custody across crashes and actual runtime isolation. Do not provision a
second journal for another alias/domain; SDK create/open_recovery and
Custody remain authoritative. AI Worker does not implement a general
multi-domain dispatcher; other domains are rejected at this boundary.
A future host must share the generic custody/journal, not create parallel
AI/non-AI workers competing for the same resources.

`ModelBinding::new` validates private descriptor, exact label commitments
(selector, model version, quantization, runtime, runtime version), Core
identity, actual artifact digest field, text-only modalities and exact LLM
operation. Local selector max 128 ASCII characters; no URL, command, arbitrary
path/args supplied by tasks. Version is mandatory; unknown stays declaration,
not executable. Native runtime_version label must include exactly one
`;sha256:<64 lowercase hex>` pin, nonzero; real runtime fingerprint including
dependencies/config belongs to trusted host. This uses existing label
commitment, not a new wire field. Historical llama.cpp label with composite
SHA is compatible as a label; version-only Ollama metadata must be explicitly
reissued under new exact identity with verified fingerprint and model
version. Do not infer identity from model name, tags, cached model presence
or public artifact commitment. ModelDeclaration remains declaration.
`ModelEvidence` is separate private host observation: verified exact
Core ProfileIdentity, runtime kind/fingerprint and configured context.
`RuntimeHost::verify_model` must independently inspect actual immutable
artifact/runtime/dependencies/version/capabilities/custody, not echo the
descriptor. `bind_evidence` compares all fields; it does not authenticate
source. Registration and actual invocation/result collection reverify
evidence. Runtime host must enforce exact bytes/config through launch,
no TOCTOU substitution, no unverified cloud alias or model load/pull.
Ollama requires exact already-loaded local runtime/model. Browser custody
and WebGPU/cache evidence are absent; WebLLM is not registered or executable.
Raw identity/selector/fingerprints are private host data only; no user-facing
catalogue or topology projection in this crate.

`AiWorker::register` receives trusted inventory/announcement and 1..64 exact
bindings; no duplicate profile, announcement profiles/caps exact sorted
set, no excess claims. Verify all model evidence before SDK registration.
SDK validates Core challenge/announcement/observation/inventory binding and
freshness, prohibits duplicate/overlapping active aliases. The authenticated
RegistrationChannel owns actual Grid registration and observation; host can
relay declarations plus observations privately to AI Architect. No invented
heartbeat/observation or refresh API. No re-registration on recovery-only
store. Grid approved API does not provide authenticated observation export
or serialized live hold+intent lookup; tests' observation and live-view
fixtures are explicitly not a production source.

## 3. Invocation and data gates

`AiWorker::create/open_recovery` wrap Worker SDK with fixed nonzero operator
data audience. `invoke` accepts the borrowed original SDK Assignment
without recovery secret, checks AI domain/operation, exact selected
ProfileRef and per-worker binding, typed parameter/input schemas. It
delegates to SDK::invoke, never calls runtime from user request directly.
SDK checks actual signatures/owner/session/registry/hold/intent via trusted
LiveGate, Core binding, fence and physical claim, durable fsync claim before
second live validation, absolute/monotonic deadlines at the invocation
edge. No duplicate physical invocation: exact prior entry Existing,
mismatch Conflict, loss/revoke/expiry after claim Unknown, no re-admission.
InputGate is an additional boundary inside the SDK executor callback, not
authorization inferred from an assignment or stored bytes. If real
live-data API unavailable, UnavailableInputGate returns Unsupported before
any bytes/launch; SDK post-claim failure is Uncertain and retains the hold.
UnavailableLiveGate fails before claim. Recovery-only invokes historical
SDK dedup only; no start, register, collect or ACK. Host must drive
watchdog/invalidate and independently supervise original process/device
even if SDK/host crashes. Native adapter contract is nonblocking bounded
start once; runtime host must check deadline at actual effect, not buffer
an authorization. No automated replay or waiting for a replacement model.

`InputGate::with_inputs` must authenticate live data audience/owner/session,
actual signed read tickets, current policy and hold+intent+fence, consent,
quota/ownership and actual refs **before reading**. Serialize boundary
against revoke/cancel/settlement through runtime launch. Return
`AuthorizedInputs` (private bundle, exact policy, ordered tickets for
parameter then every input) plus `InputPolicy`. Worker independently checks
Core DataTicket.bind against original assignment/current policy, exact
audience/direction/payload/fence, unique ticket IDs and expiry no later
than intent/runtime deadline, both before domain processing and at the
prelaunch edge. This is structural validation, not signature verification.
Cryptographic authentication and actual authorization remain mandatory
host obligations before I/O. SDK data_access remains structural-only
Unsupported; no bypass via calling that method or treating a valid ticket
as permission. No real live host gate/provider supplied in this crate.

`encode_inference` verifies exact AI parameter frame/ref, task semantic
binding, hard requirements, operation/profile, every input format/bytes/
digest. Current implementation only LLM, only text inputs and one text
output, input aggregate <=64 KiB, parameter frame <=32 KiB, runtime JSON
<=512 KiB. Objective/expected result and explicitly selected inputs are
data in ordered user messages; no conversation reconstruction, system
override, tool/function calls, arbitrary execution or hidden context.
InputPolicy independently validates actual content, quota, actual tokenizer
including template overhead, privacy/credentials on original/normalized and
serialized payload. Require input_tokens>0 and input+max_output<=configured
context. ModelEvidence rechecked, clocks sampled again and tickets rebound.
Host must sample from same trusted nonregressive SDK clock basis; at actual
launch also check all current auth, clocks, immutable runtime identity,
physical resources and durable process identity. No token estimate from
bytes. Only fixed runtime kind and endpoint, exact selector and bounded
body enter runtime; no grants/signatures/recovery secret/owner identifiers
in JSON. Correlation only to trusted process supervisor. On launch error
may have escaped; SDK marks Unknown and requests cooperative cancel.
Input bytes not journaled; Attempt retains private bound parameters and
identity in memory until settlement, capped 4096; no raw output cache or
logs, no guarantee of zeroization. Host must protect memory/IPC/journal
and avoid logging any private fields/errors.

## 4. Runtime adapters and logical results

`RuntimeHost` is the local trusted process/device supervisor and runtime
transport interface. It receives a single Launch with immutable ModelBinding,
exact lease correlation, resources, inference body and UTC/monotonic
deadline; only fixed host configured process/socket/endpoint, not request
selected. `UnavailableRuntime` fails closed. No production native supervisor
implementation or network client that bypasses custody/gates in the
library. Implemented protocol adapters:
- llama.cpp: one bounded non-streaming POST /v1/chat/completions, exact
  model, max_tokens, temperature=0, cache_prompt=false. Accept one complete
  chat.completion response for exact model, one assistant choice index 0,
  finish_reason stop or length, positive usage within limits. No tool or
  function call; length means Partial, not Completed. No TPS or invented
  TTFT. Host must ensure dedicated offline pinned runtime, no tools/agent,
  actual response from exact invocation and complete drain.
- Ollama: one /api/chat streaming request, exact local model, num_predict
  and num_ctx, think=false, temperature=0. No /api/pull, no /api/generate
  loading, no alternate model or URL; host verifies existing loaded local
  model, immutability and exclusive custody. Decode bounded complete
  NDJSON from exact model, typed records, exactly one terminal last,
  stop/length, no tool calls or extra reasoning output. Unknown EOF,
  malformed/duplicate typed fields, wrong model, unexpected finish, no
  usage, extra terminal, invalid output bounds or transport loss reject.
  No real Ollama daemon started or tested in this task; codec/host path
  integration fixture only.
- WebLLM: runtime enum recognized for explicit identity; registration,
  encode/decode and invocation unavailable. No GPU/cache/download or
  browser API. LOXI41 must implement real browser host/custody, loaded
  artifact identity, authenticated data bridge, durable lifecycle, independent
  stop evidence, resource isolation; native Worker SDK uses Unix journal
  and is not a browser WASM runtime. AI contracts alone have tested
  no_std/WASM canonical codecs, not this native crate.

`collect` only for exact Running correlation; never after Unknown,
CancelRequested, expiry or recovery-only. OutputGate authenticates original
assignment/current policy, live hold/intent/owner/session/revocation and
output authorization before reading runtime terminal. Missing gate => no
read or stage. RuntimeHost::terminal supplies authenticated original frame
after complete drain, or None for pending (not permission to retry execution).
Terminal response <=1 MiB, exact correlation, monotonic observed timestamps
within launch/deadline and current clock; validate actual model evidence
again, bounded decode and actual usage matches prelaunch tokenizer.
No automatic polling or replay; explicit pending read can be checked
again, consumed/uncertain terminal is never collected/staged twice.
OutputAccess.authorize validates actual bytes, format/limits, credentials
and quota under live gate, returns exact signed StageWrite ticket. Verify
Core bind, AI output spec, bytes/hash/size, no overwrite of input/parameter.
Construct ResultReport using existing AI/Core types and digest; bind
operation/key/profile/semantic digest/status/output exactly. Separate
authorized report ticket/ref, distinct output/report IDs and tickets,
no existing input alias. Both tickets rebound with fresh live clock before
one atomic private stage of text and canonical report; host authenticates
signatures/authority/actual content and quotas at effect boundary. The
callback is the only permitted staging path. Before calling stage the
worker retains the exact private report (including output ref) and report
ref in its Attempt as Uncertain. Stage Ok changes that state to Stored,
meaning private durable storage only, not publish/stop; only successful
return from the entire gate with the same report/ref changes it to
Accepted. Stage Err does not prove absence of a storage effect. Stage
error, lost result, gate error after stage, unwind or failed final binding
leave staging unresolved and prohibit every ACK, settlement and replay
for that attempt. Collection is closed before invoking privileged code;
only an explicit authenticated pending return or a normal failure before
any terminal read permits another collection attempt. Failure before any
stage call is distinguishable from a lost storage response. No storage, ticket
issuer, public result URL, settlement query or publisher implemented.
If no real data authorization, UnavailableOutputGate fails closed;
only test fixtures implement these gates. No claims of production stage.

`RuntimeObservation` private candidate evidence, not aggregated catalogue
metrics or independent metering. Exact lease correlation and
ExecutionDimensions, observed monotonic duration and optional first text
from authenticated original stream, authenticated UTC end, logical status and usage tokens from exact parsed response.
Ollama decode duration only positive, <= actual observed execution duration,
matching terminal usage/output count, no tool calls, TTFT present and Completed (not Partial). Native
nonstreaming llama does not infer TTFT/TPS. Host must authenticate actual
sample source, terminal outcome and timing before AI Architect ingestion;
a staged or partial logical result alone is not a completed execution
sample. No TPS for llama.cpp/WebLLM, no invented metrics. AI Architect
owns dedup/window/aggregation; no new metric wire.

## 5. Cancellation, ACK and recovery

`cancel/watchdog/invalidate/status/settle` delegate exact SDK lifecycle,
one canonical journal, no parallel release or custom durable state.
Cancel signals only tracked original process identity; no PID reuse,
release or physical proof from cancellation/timeouts/disconnect/silence/
result/TTL. Host independent supervisor must prove all relevant original
activity ceased including descendants/device/outputs. `terminal_ack`
uses SDK::terminal_ack with wrapping OriginalStopAuthority, never derives
ACK from runtime terminal or returns synthetic proof. Completed/Partial
requires exact Accepted ResultReport digest/status/key via AI bind_success_ack,
correlation equal original lease, checked again before signing. No success
ACK without accepted stage or with mismatched report. Failed/Cancelled
only actual positive original stop authority and evidence that no stage
was called in this instance (under the host gate contract). Unknown or
confirmed storage followed by gate failure prohibits every terminal ACK,
even if the supervisor offers a positive physical stop or exact success
digest. No sign or ACK journal write in those cases. A staged success
cannot be relabeled. Cancellation does not resolve staging uncertainty.
No ACK if no attempted runtime binding; prelaunch errors after SDK claim
remain unresolved until independent recovery. SDK persists ACK before
sign, independent supervisor signature still required by Grid. Worker
hold remains active until authentic Grid receipt/proof accepted and
persisted by SDK. Receipt replay exact only; no release from local terminal.
After settlement private attempt removed; duplicate receipt handled by
SDK, no new ACK signing after removal. SDK status is authoritative:
output uncertainty is private and does not fabricate a journal state
transition or a new release proof. The SDK does not persist AI staging
identity; before the actual storage effect the trusted host must durably
bind the exact correlation, output/report refs and disposition, including
lost responses and crash recovery. This crate's Attempt is memory only.
Recovery-only cannot restore runtime permission from journal; no
stage/ACK on reopen. Generic Core Recovery and SDK SettlementAuthority
authenticate cessation and receipt, but have no exact AI output
disposition binding. Therefore the wrapper refuses generic Recovery
settlement for active staged/possibly staged rows, and all active rows
on reopen where that disposition is unavailable. This deliberately
retains the hold until a separately authorized domain recovery protocol
can prove exact storage disposition; none is implemented. Known
pre-stage live rows may use existing SDK recovery authority. An exact
already durable ACK or authenticated settled receipt replay still uses
SDK checks; no new ACK on reopen. No global clock/physical custody
continuity proof invented.

## 6. Inventory and migration boundaries

Read-only inventory: historical sdk/ai/src/worker.mjs (generic adapter and
legacy web/search/mock modes not migrated), llama-exact.mjs (pinned local
GGUF/executable+libs, private unix socket, one POST, no tool paths,
dedicated process group), runtime-observation.mjs (declared identity and
Ollama decode evidence), ai-extension/offscreen.js (local journal,
guarded dispatch, quarantine and stream drain), ollama.js (local tags/show,
exact model, bounded chat, no pull), webllm.js (WebGPU/cache/load and
engine lifecycle); approved AI contracts, Core DataTicket/identity,
Worker SDK and Grid actual APIs, AI Architect trust boundaries.
LOXI6–14: separate declarations/evidence and exact stable profile through
AI contracts; raw hash not public identity. Unknown cannot be executed.
LOXI15–20: Principal/Coordinator owns choice, trace, reevaluation and
mission orchestration; no duplicate semantic logic. Legacy worker/auction
IDs, ex1_/lp1_/lr1_ IDs, JSON task payload, legacy JWT, offscreen browser
journal and HTTP/WebSocket cannot be reused as Core authority or translated
implicitly. Reissue canonical task/profile/refs with authenticated
identity and verified bytes; never mutate existing lease or retry after
Unknown. LOXI21–24 operation contracts preserved; only native text LLM
supported here, no claim of images/video/audio/compute/embeddings or
tool/structured execution. LOXI25 historical dedicated llama adapter
provides reference for pinned local process; production supervisor not
ported in this ticket because actual live Grid/data/stop APIs are absent.
No legacy credential storage, migration of journal or production transport.

## 7. Evidence and reproduction

Cache ignored .local/cargo-home, copied existing registry index/cache and
exact Git db from AI Architect sibling; seeded Worker SDK commit via
process-scoped git CLI file-only rewrite and empty registry during seed,
then cargo generate-lockfile --offline. No downloads/global config/tokens.
Run native:

```sh
export CARGO_HOME="$PWD/.local/cargo-home" CARGO_NET_OFFLINE=true
cargo fmt --check
cargo check --offline --locked
cargo test --offline --locked
```

Tests reuse a bounded subset of approved Worker SDK fixture infrastructure
(real pinned Grid challenge/signatures, admit/dispatch/ack/journal) with
new AI domain-specific cases, not historical suites. Real Grid/SDK, two
AI profiles/owners and a foreign domain with common atom; runtime,
live-view, input/output gates, tokenizer, custody, control and independent
stop/receipt authority synthetic fixtures. Tests verify no start before
durable Claimed, exact dedup, cross-domain/mismatch/owner/revoke/expiry/
hold/edge failures, invalid bytes/params/tickets/credential/quota/actual
model evidence, bounded runtime protocol/no tools, result/metrics binding,
no read on missing gate, no stage on wrong ref/ticket/digest, no replay on
stage/terminal failure, positive fixture ACK + real Grid receipt, cancellation
and no release. P1 regression covers stage Ok followed by gate Err, stage
effect followed by Err, unwind during/after stage, exact correlation,
all ACK states, no signature/receipt/journal release, generic recovery
rejection before/after reopen, cancel and invocation dedup; a pre-stage
failure with positive original-stop fixture can still settle through
real Grid. Synthetic authority/storage only. Actual child test process abrupt exit 73 after durable claim
and fsynced marker, recovery-only no restart. No real physical runtime
invoked through distributed path. No claims of real browser/Ollama, production
clock, actual independent physical stop, authenticated live data API or
external network interoperability.

Optional **standalone codec smoke** (not SDK/worker integration):
```sh
cargo test --offline --locked --example llama_standalone
cargo build --offline --locked --example llama_standalone
python3 fixtures/llama-standalone.py
```
The example test uses synthetic response frames only, no model process:
Completed with trimmed exact text "12" passes; Partial with "12",
Completed with prose and Completed with an incorrect value fail.
Only existing authorized Qwen2.5-0.5B-Instruct Q4_K_M GGUF, path
sdk/ai/.local/llama-exact/model.gguf, SHA256
74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db.
GGUF v3 inspection: qwen2, 291 tensors, training context 32768,
file_type 15. Installed llama-server version 0.9.0 build 12110 commit
cd959bae9; historical composite binary/libs digest
9be695fe81e195f35e9d1397d5c4a9946b710b83015ec0dd24ce35eee163a8d1
verified. Local model version label content-addressed sha256 (not a claim
of upstream tag). One dedicated private Unix socket child, offline/no
agent/no web UI, CPU 2 threads, context 2048, max 16 output tokens; fixed
synthetic prompt, Rust encode/decode used. No existing llama-server
process found, no existing service reused. Session 34596: actual inference
response decoded successfully, arithmetic correct, model text was
"The result of 7 + 5 is 12." instead of exactly "12"; strict smoke
assertion exited 101 (script exit 1). **Not a full smoke PASS**. Original
child waited and no remaining llama-server PID observed (23926). No
retry or fallback, no claim of real distributed acceptance or physical
proof beyond observed original child wait. No artifact/legacy env
modification, no downloads or charges. The strict smoke now requires
Completed as well as the existing exact trimmed-text assertion; the
actual inference was not repeated, and this earlier failure remains.

## 8. Gates remaining

Production requires authenticated Grid observation/hold/intent/deadline
source and live serialized data authorization, issuance and real provider/
atomic private report+output staging; host-native process/device
supervisor, actual immutable artifact/runtime verification, trusted clock,
quota/tokenizer/privacy validation, authenticated transport and receipt/
recovery custody with independent positive stop evidence and durable
exact AI staging disposition/recovery authorization. No API in
approved Grid supplies these by merely receiving Assignment; missing
gates fail closed. Standalone smoke and fixture integration cannot close
these gaps. LOXI41 browser boundary and LOXI28 Coordinator remain outside.
