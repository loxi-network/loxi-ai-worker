# LOXI-40 B2 — local runtime boundary (no listener)

## Scope and inventory

This candidate extends only AI Worker at base e982bc4323d0636c6f3e2d4b6b5008d2ff3f7748,
tree 459d203b413dc16b82239a641549ccaf4de55b5c. It preserves the existing
distributed Worker SDK, runtime codec, canonical AI/Core wire and dependency
pins. Coordinator/host B1 reference: merged 78474cff0be33169c3d26cc65ca70f137dca454a,
tree a9e3077117c3ed3aa55e27e0b2013775771747a2. No dependency on Coordinator
or host; later privileged composition maps the exact local invocation and
report to its existing LocalStopped outcome, with independent verification.

Read-only installation inventory: Homebrew llama.cpp 0.9.0 has llama-cli,
llama-completion and llama-server, installed llama.h, libllama and
dependencies (including ggml); no approved Rust llama FFI dependency in the
existing locked cache. The header exposes llama_tokenize,
llama_chat_apply_template, llama_decode, llama_sampler_sample,
llama_vocab_is_eog, llama_token_to_piece and llama_synchronize. It documents
the abort callback as CPU-only and chat template support as a predefined
subset. The CLI links the CLI/server implementation libraries and TLS
libraries. Installed symbols alone establish neither no-listener isolation
nor exact per-invocation accounting, provenance or physical cessation.
An embedded native runner may be viable with an audited pinned ABI,
explicit template/tokenization and generation accounting, bounded framed
IPC, supervised process/device isolation, and independent stop evidence.
There is no approved adapter providing all those guarantees today.
CLI stdout, performance logs, exit codes or EOF cannot substitute for a
typed complete response and independently verified stop. A server (even
loopback/private socket) is not a no-listener solution. The existing GGUF
Qwen2.5-0.5B-Instruct Q4_K_M (491400032 bytes per supplied inventory)
and smoke session 34596 remain unchanged: strict exact-12 smoke FAILED
(prose rather than exact answer); no rerun, relaxed criterion, model
loading, live inference, download, installation or credential access.
No unsafe FFI or subprocess model launcher is introduced. This is a
fail-closed seam, not an inference implementation or production proof.

## Exact local selection and lifecycle

The private privileged Rust LocalWorker takes a Selection with the exact
canonical TaskRequest (owner, request key, operation/profile, resource
minimum, ordered refs, policy and validity), mission/session/task ID, effect
sequence, exact local alias, physical slot commitment, original invocation
and UTC/monotonic runtime bounds. A provisioned LocalModel wraps the existing
ModelBinding and an independently authenticated tokenizer/template/config
commitment. Only text llama.cpp LLM is supported; no tools, payment,
automatic retry, provider fallback, arbitrary shell command or endpoint.
The existing encode_inference and decode_inference helpers supply exact
parameter/input validation, limits, and bounded request/response codecs.
The llama response record shape is private IPC data for a future native
runner, not a request to an HTTP service. No new canonical codec is defined.

Mandatory Authority::with_start authenticates the original selection,
scope, current live consent, resource and data authority before read.
StartAccess reads exact bounded parameter/input bytes and independently
tokenizes the actual template and prepared request; no estimation or
trust in a provider's claimed token count. The worker checks profile,
actual model evidence (artifact/descriptor/runtime fingerprint/context),
tokenizer and exact request digest, limits and both exclusive deadlines.
It prepares an Intent with canonical task digest and private prepared
request digest, then requires durable slot claim and exact current
readback before a single nonblocking Runtime::launch. A fresh live edge
authorization and model verification occur within that serialized boundary.
Actual supervisor must persist original process/device custody before the
physical launch, validate the exact edge and never buffer an authorization.
Only a correlated original Handoff permits the durable Running transition.
No opaque local selector is a path/command; no scope or credentials are
included in model messages.

Custody is an independent required adapter: physical slot shared across
all aliases and distributed workers; durable anti-replay claim, exact CAS,
authenticated current record and readback within the serialized boundary,
including prior/final checks. The trusted custodian must distinguish virgin
from lost/rolled-back state and retain invocation/task tombstones.
Record contains immutable intent, revision, phase, original handoff and
staging/disposition identities, but no raw private prompt or credentials.
No production Custody implementation is provided in B2. The driver is
single-use and intentionally has NO reset/release/reopen/recovery API,
including after a successful Finished record. A separately reviewed
recovery/release protocol is needed to safely reuse the physical slot;
no new instance may bypass retained custody or an unresolved distributed
claim. Loss/ambiguity must not be interpreted as no effect. If a claim or
CAS response is lost, independent supervisor custody remains authoritative.

## Collection, cancellation and disclosure

The driver closes collection before privileged code and durably marks
Collecting before the only original terminal read. None/pending, missing,
malformed or uncertain response closes this attempt; there is no polling
or retry in this candidate. Current collect gate authenticates original
invocation, full drained response and actual counters, verifies exact
model/tokenizer identity again, checks both clocks and bounds, and checks
the B2 terminal envelope before passing the original bytes unchanged to
the existing codec. The envelope, choice, message and usage must be JSON
objects with unambiguous relevant fields (duplicate keys rejected).
The required discriminator is exactly `chat.completion`, as in the
approved llama.cpp codec: missing, null, incompatible or malformed values
are rejected. Exactly one choice is required. Any choice `delta` field,
including null, contradicts a complete terminal. A message `refusal`
may be absent or explicitly null only; any non-null value is rejected.
Unknown non-semantic metadata is ignored. No parse/reserialize step
can erase evidence of duplicate fields or change the raw commitment.
Invalid frames retain Collecting without stop, staging, disclosure,
Finished, replay or release. The distributed codec is unchanged.
Prompt tokens must equal the independently observed
prelaunch count; output must fit the exact limits; length is Partial and
must exhaust the authorized output-token budget. Stop finish is logical
completion only. There is no quality claim or physical stop inference.

Independent StopAuthority must positively establish cessation of the
original invocation, descendants, device work and outstanding side effects.
Exit, interrupt, timeout, silence, EOF, missing entry, terminal response
and cancellation acknowledgement are not that evidence. Its returned
private proof must bind exact handoff and original response digest.
The live collect gate authorizes output and report refs. Canonical
ResultOutput and ResultReport bind exact original task/profile/parameters,
status and bytes; report ref must match its canonical frame and be distinct
from output and inputs. No report is accepted for an unknown finish,
wrong model or token count, unresolved stop, or unauthorized storage.

Before any stage effect, the exact plan (report, report ref, original
stop evidence, counters and end clock) is durably CASed as Staging.
A separate live stage gate must atomically store both output and canonical
report, with exact current authorization and deadlines, and return
authenticated durable readback. Driver compares original refs, output bytes,
canonical frame and decoded report. Independent StopAuthority verifies
actual disposition, returns an exact combined stop/disposition evidence
binding, which is retained in Finished CAS. Fresh disclosure authorization
is required after that CAS, under exact current custody. Only then does
the driver return a LocalStopped candidate. Failure after stage, after
CAS, or at disclosure is not absence of storage, and never releases the
slot, replays or fabricates another outcome. Coordinator's later
Authority::verify_result must independently verify actual original stop,
disposition, source and current owner disclosure again; the returned shape
is not authority.

Separate control can signal only the original durable invocation, even
after execution expiry or ambiguous launch. CancelIssued is persisted
before the signal, retains any possible stage, and is not stop or release.
Control has independently authenticated current expiry and nonregressive
clock; execution permission is not control permission. No new collection,
replay or second cancel follows a cancel attempt. Supervisor remains
responsible even if the local worker is dropped, clocks regress or
custody is inaccessible. B2 does not recover missing process identities,
authorize data from shape, invent physical evidence, or construct Grid
leases, holds, ACKs or settlement receipts.

## Verification and remaining integration gates

Existing Cargo.lock and Core/AI/SDK pins unchanged. Run one offline lane:

```sh
export CARGO_HOME="$PWD/.local/cargo-home"
export CARGO_TARGET_DIR="$PWD/.local/target-b2"
export CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=1
cargo fmt -- --check
cargo check --offline --locked
cargo test --offline --locked --test local_runtime -- --test-threads=1
cargo test --offline --locked -- --test-threads=1
```

Versioned B2 fixtures use real file creation, private modes, fsync,
atomic rename/readback and a harmless bounded /usr/bin/true child, with
explicitly synthetic independent custody, clocks, auth, runtime,
tokenization and stop/disposition evidence. No actual model is loaded.
The fixture filesystem is not a production authenticated antirollback
anchor or cross-process resource authority. Tests check single start and
retention, corrupt/missing record, unknown/ambiguous launch, expiry,
cancel, wrong artifact/tokenizer/usage/report/stop, complete/partial,
stage corruption/lost result and denied disclosure. R2 raw-frame regressions
cover mixed/null delta, non-null refusal, incompatible/malformed/missing
discriminator, duplicate relevant keys and non-object structures, with
positive complete/partial and null-refusal cases retaining the exact raw
response commitment. Physical process
exit without independent stop evidence is rejected.

Open gates: actual independent durable slot/anchor and recovery/release,
host/owner authentication, live revocation and monotonic clock, private
data authorization/atomic staging, immutable installed artifact/runtime/
tokenizer evidence, no-listener embedded runner and nonblocking handoff,
bounded authenticated completion transport, process/device/descendant
stop evidence and shared physical exclusivity. B1's actual HTTP/Pending,
provider, credentials and transport remain separately unresolved. No
production integration, B2 inference, Grid/UI or historical changes.
