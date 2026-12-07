use crate::{
    ai::{self, LabelField, Modality, Operation},
    core as c, Error, Result,
};
use serde::{Deserialize, Serialize};

pub const MAX_RUNTIME_FRAME: usize = 1024 * 1024;
pub const MAX_RUNTIME_REQUEST: usize = 512 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeKind {
    LlamaCpp,
    Ollama,
    WebLlm,
}
impl RuntimeKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::LlamaCpp => "llama.cpp",
            Self::Ollama => "ollama",
            Self::WebLlm => "webllm",
        }
    }
}

/// Private operator configuration. Constructor establishes exact commitment
/// equality, NOT authentication of bytes, runtime, installed model or custody.
#[derive(Clone)]
pub struct ModelBinding {
    descriptor: ai::ProfileDescriptor,
    selector: String,
    runtime: RuntimeKind,
    version: String,
    quantization: String,
    runtime_version: String,
    runtime_fingerprint: c::Digest,
}
impl ModelBinding {
    pub fn new(
        descriptor: ai::ProfileDescriptor,
        selector: String,
        runtime: RuntimeKind,
        version: String,
        quantization: String,
        runtime_version: String,
    ) -> Result<Self> {
        descriptor.validate()?;
        let d = &descriptor.declaration;
        // Restricted local selector, never URL, command, path or shell argument
        // selected by a task. Host additionally verifies no cloud/pull alias.
        if selector.is_empty()
            || selector.len() > 128
            || !selector.as_bytes()[0].is_ascii_alphanumeric()
            || !selector
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':' | b'/'))
            || selector.contains("..")
            || selector.contains("://")
            || d.selector != Some(LabelField::Selector.commitment(&selector)?)
            || d.version != Some(LabelField::Version.commitment(&version)?)
            || d.quantization != Some(LabelField::Quantization.commitment(&quantization)?)
            || d.runtime != Some(LabelField::Runtime.commitment(runtime.label())?)
            || d.runtime_version != Some(LabelField::RuntimeVersion.commitment(&runtime_version)?)
        {
            return Err(Error::Correlation);
        }
        // Implemented adapters are deliberately text-only. Do not advertise
        // tools/structured/multimodal/compute from a model name or capability.
        if d.operations
            .as_ref()
            .is_none_or(|v| v.0 != [Operation::Llm])
            || d.input_modalities
                .as_ref()
                .is_none_or(|v| v.0 != [Modality::Text])
            || d.output_modalities
                .as_ref()
                .is_none_or(|v| v.0 != [Modality::Text])
        {
            return Err(Error::Unsupported);
        }
        // Commit the exact native runtime fingerprint as part of the existing
        // runtime_version label. A bare version string is not a binary pin.
        // No new profile ID or wire field; old version-only profiles must be
        // explicitly reissued by their authority.
        let mut pins = runtime_version
            .split(';')
            .filter_map(|s| s.strip_prefix("sha256:"));
        let pin = pins.next().ok_or(Error::Invalid)?;
        if pins.next().is_some()
            || pin.len() != 64
            || !pin
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(Error::Invalid);
        }
        let mut fingerprint = [0u8; 32];
        for (i, b) in fingerprint.iter_mut().enumerate() {
            *b = u8::from_str_radix(&pin[i * 2..i * 2 + 2], 16).map_err(|_| Error::Invalid)?;
        }
        if fingerprint == [0; 32] {
            return Err(Error::Invalid);
        }
        Ok(Self {
            descriptor,
            selector,
            runtime,
            version,
            quantization,
            runtime_version,
            runtime_fingerprint: c::Digest(fingerprint),
        })
    }
    pub fn descriptor(&self) -> &ai::ProfileDescriptor {
        &self.descriptor
    }
    pub fn reference(&self) -> Result<c::ProfileRef> {
        Ok(self.descriptor.reference()?)
    }
    pub fn selector(&self) -> &str {
        &self.selector
    }
    pub fn runtime(&self) -> RuntimeKind {
        self.runtime
    }
    pub fn version(&self) -> &str {
        &self.version
    }
    pub fn quantization(&self) -> &str {
        &self.quantization
    }
    pub fn runtime_version(&self) -> &str {
        &self.runtime_version
    }
    pub fn context_tokens(&self) -> u64 {
        self.descriptor.declaration.context_tokens.unwrap_or(0)
    }
    pub fn runtime_fingerprint(&self) -> c::Digest {
        self.runtime_fingerprint
    }
    /// Structural binding of authenticated host evidence; not attestation by
    /// itself. Evidence must come from independent inspection of the actual
    /// pinned artifact, runtime and configured profile, not request fields.
    pub fn bind_evidence(&self, evidence: &ModelEvidence) -> Result<()> {
        evidence.identity.validate()?;
        if evidence.identity != self.descriptor.identity()?
            || evidence.runtime != self.runtime
            || evidence.runtime_fingerprint != self.runtime_fingerprint
            || evidence.configured_context_tokens != self.context_tokens()
        {
            return Err(Error::Correlation);
        }
        Ok(())
    }
}
/// Trusted host's private observed identity, separate from ModelDeclaration.
/// Do not serialize this as a catalogue declaration or expose raw digests.
pub struct ModelEvidence {
    pub identity: c::ProfileIdentity,
    pub runtime: RuntimeKind,
    pub runtime_fingerprint: c::Digest,
    pub configured_context_tokens: u64,
}

/// Private bytes from authenticated live host data access. No credentials,
/// tickets, owner or endpoints are serialized into inference requests.
pub struct InputBundle {
    pub parameters: Vec<u8>,
    pub inputs: Vec<Vec<u8>>,
}
#[derive(Serialize)]
struct Message<'a> {
    role: &'static str,
    content: &'a str,
}
#[derive(Serialize)]
struct LlamaRequest<'a> {
    model: &'a str,
    messages: &'a [Message<'a>],
    max_tokens: u16,
    temperature: u8,
    stream: bool,
    cache_prompt: bool,
}
#[derive(Serialize)]
struct OllamaOptions {
    num_predict: u16,
    num_ctx: u64,
    temperature: u8,
}
#[derive(Serialize)]
struct OllamaRequest<'a> {
    model: &'a str,
    messages: &'a [Message<'a>],
    stream: bool,
    think: bool,
    options: OllamaOptions,
}
/// Local runtime protocol, not Core wire or a public HTTP endpoint.
pub struct InferenceRequest {
    kind: RuntimeKind,
    bytes: Vec<u8>,
}
impl InferenceRequest {
    pub fn kind(&self) -> RuntimeKind {
        self.kind
    }
    pub fn path(&self) -> &'static str {
        match self.kind {
            RuntimeKind::LlamaCpp | RuntimeKind::WebLlm => "/v1/chat/completions",
            RuntimeKind::Ollama => "/api/chat",
        }
    }
    pub fn body(&self) -> &[u8] {
        &self.bytes
    }
}

/// One deterministic, text-only request. Objective/expected result and
/// explicitly authorized context are sent as data, no execution of tools,
/// arbitrary commands, URLs, runtime args or implicit conversation.
pub fn encode_inference(
    model: &ModelBinding,
    request: &c::TaskRequest,
    input: &InputBundle,
) -> Result<(ai::TaskParameters, InferenceRequest)> {
    if input.parameters.len() > ai::MAX_TASK_PARAMETERS_BYTES || input.inputs.len() > 8 {
        return Err(Error::Limit);
    }
    let params = ai::TaskParameters::decode_bound(&input.parameters, request, model.descriptor())?;
    let ai::Parameters::Llm { max_output_tokens } = params.parameters else {
        return Err(Error::Unsupported);
    };
    if input.inputs.len() != params.inputs.0.len() {
        return Err(Error::Correlation);
    }
    let mut messages = vec![Message {
        role: "user",
        content: params.objective.as_str(),
    }];
    if let Some(expected) = &params.expected_result {
        messages.push(Message {
            role: "user",
            content: expected.as_str(),
        });
    }
    let mut bytes = 0usize;
    for ((spec, reference), content) in params
        .inputs
        .0
        .iter()
        .zip(&request.requirement.inputs.0)
        .zip(&input.inputs)
    {
        if spec.format != ai::PayloadFormat::TextPlain {
            return Err(Error::Unsupported);
        }
        bytes = bytes.checked_add(content.len()).ok_or(Error::Limit)?;
        if bytes > ai::MAX_CONTEXT_BYTES as usize {
            return Err(Error::Limit);
        }
        spec.format.verify_bytes(reference, content)?;
        messages.push(Message {
            role: "user",
            content: std::str::from_utf8(content).map_err(|_| Error::Invalid)?,
        });
    }
    let body = match model.runtime {
        RuntimeKind::LlamaCpp => serde_json::to_vec(&LlamaRequest {
            model: model.selector(),
            messages: &messages,
            max_tokens: max_output_tokens,
            temperature: 0,
            stream: false,
            cache_prompt: false,
        }),
        RuntimeKind::Ollama => serde_json::to_vec(&OllamaRequest {
            model: model.selector(),
            messages: &messages,
            stream: true,
            think: false,
            options: OllamaOptions {
                num_predict: max_output_tokens,
                num_ctx: model.context_tokens(),
                temperature: 0,
            },
        }),
        RuntimeKind::WebLlm => return Err(Error::Unsupported),
    }
    .map_err(|_| Error::Invalid)?;
    if body.len() > MAX_RUNTIME_REQUEST {
        return Err(Error::Limit);
    }
    Ok((
        params,
        InferenceRequest {
            kind: model.runtime,
            bytes: body,
        },
    ))
}

#[derive(Deserialize)]
struct ChatMessage {
    role: String,
    content: String,
    #[serde(default)]
    tool_calls: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    function_call: Option<serde_json::Value>,
    #[serde(default)]
    thinking: Option<String>,
}
impl ChatMessage {
    fn check(&self) -> Result<()> {
        if self.role != "assistant"
            || self.tool_calls.as_ref().is_some_and(|t| !t.is_empty())
            || self.function_call.is_some()
            || self.thinking.as_ref().is_some_and(|s| !s.is_empty())
            || self.content.contains('\0')
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}
#[derive(Deserialize)]
struct Choice {
    index: u32,
    message: ChatMessage,
    finish_reason: String,
}
#[derive(Deserialize)]
struct Usage {
    prompt_tokens: u64,
    completion_tokens: u64,
}
#[derive(Deserialize)]
struct LlamaResponse {
    id: String,
    object: String,
    model: String,
    choices: Vec<Choice>,
    usage: Usage,
    #[serde(default)]
    error: Option<serde_json::Value>,
}
#[derive(Deserialize)]
struct OllamaRecord {
    model: String,
    done: bool,
    #[serde(default)]
    message: Option<ChatMessage>,
    #[serde(default)]
    done_reason: Option<String>,
    #[serde(default)]
    prompt_eval_count: Option<u64>,
    #[serde(default)]
    eval_count: Option<u64>,
    #[serde(default)]
    eval_duration: Option<u64>,
    #[serde(default)]
    error: Option<serde_json::Value>,
}

/// Logical runtime result only. Never physical stop, settlement or authority.
pub struct DecodedText {
    text: String,
    status: ai::ResultStatus,
    prompt_tokens: u64,
    output_tokens: u64,
    decode_duration_ns: Option<u64>,
}
impl DecodedText {
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn status(&self) -> ai::ResultStatus {
        self.status
    }
    pub fn prompt_tokens(&self) -> u64 {
        self.prompt_tokens
    }
    pub fn output_tokens(&self) -> u64 {
        self.output_tokens
    }
    pub fn decode_duration_ns(&self) -> Option<u64> {
        self.decode_duration_ns
    }
}

/// Decode the complete bounded response only after authenticated host confirms
/// transport drain. EOF alone, malformed response, extra terminal or unknown
/// finish reason never creates a terminal result.
pub fn decode_inference(
    model: &ModelBinding,
    params: &ai::TaskParameters,
    raw: &[u8],
) -> Result<DecodedText> {
    params.validate()?;
    if raw.is_empty() || raw.len() > MAX_RUNTIME_FRAME {
        return Err(Error::Limit);
    }
    let ai::Parameters::Llm { max_output_tokens } = params.parameters else {
        return Err(Error::Unsupported);
    };
    let (text, finish, prompt_tokens, output_tokens, duration) = match model.runtime {
        RuntimeKind::LlamaCpp => {
            let mut r: LlamaResponse = serde_json::from_slice(raw).map_err(|_| Error::Invalid)?;
            if r.id.is_empty()
                || r.id.len() > 256
                || r.object != "chat.completion"
                || r.model != model.selector()
                || r.error.is_some()
                || r.choices.len() != 1
            {
                return Err(Error::Correlation);
            }
            let c = r.choices.pop().ok_or(Error::Invalid)?;
            if c.index != 0 {
                return Err(Error::Invalid);
            }
            c.message.check()?;
            (
                c.message.content,
                c.finish_reason,
                r.usage.prompt_tokens,
                r.usage.completion_tokens,
                None,
            )
        }
        RuntimeKind::Ollama => {
            let mut text = String::new();
            let mut end = None;
            // The host must attest normal complete drain; no acceptance of
            // terminal followed by another record. All records exact model.
            for line in raw.split(|b| *b == b'\n') {
                if line.iter().all(|b| b.is_ascii_whitespace()) {
                    continue;
                }
                if end.is_some() {
                    return Err(Error::Invalid);
                }
                let r: OllamaRecord = serde_json::from_slice(line).map_err(|_| Error::Invalid)?;
                if r.model != model.selector() || r.error.is_some() {
                    return Err(Error::Correlation);
                }
                let message = r.message.ok_or(Error::Invalid)?;
                message.check()?;
                if text
                    .len()
                    .checked_add(message.content.len())
                    .ok_or(Error::Limit)?
                    > params.outputs.0[0].max_bytes as usize
                {
                    return Err(Error::Limit);
                }
                text.push_str(&message.content);
                if r.done {
                    end = Some((
                        r.done_reason.ok_or(Error::Invalid)?,
                        r.prompt_eval_count.ok_or(Error::Invalid)?,
                        r.eval_count.ok_or(Error::Invalid)?,
                        r.eval_duration.filter(|n| *n > 0),
                    ));
                } else if r.done_reason.is_some()
                    || r.prompt_eval_count.is_some()
                    || r.eval_count.is_some()
                    || r.eval_duration.is_some()
                {
                    return Err(Error::Invalid);
                }
            }
            let (finish, prompt, output, duration) = end.ok_or(Error::Uncertain)?;
            (text, finish, prompt, output, duration)
        }
        RuntimeKind::WebLlm => return Err(Error::Unsupported),
    };
    let status = match finish.as_str() {
        "stop" => ai::ResultStatus::Completed,
        "length" => ai::ResultStatus::Partial,
        _ => return Err(Error::Uncertain),
    };
    params.validate()?;
    if prompt_tokens == 0
        || output_tokens == 0
        || output_tokens > u64::from(max_output_tokens)
        || prompt_tokens
            .checked_add(output_tokens)
            .ok_or(Error::Limit)?
            > model.context_tokens()
        || text.trim().is_empty()
        || text.contains('\0')
        || text.len() as u64 > params.outputs.0[0].max_bytes
        || text.len() as u64 > ai::MAX_TEXT_RESULT_BYTES
    {
        return Err(Error::Limit);
    }
    Ok(DecodedText {
        text,
        status,
        prompt_tokens,
        output_tokens,
        decode_duration_ns: duration,
    })
}
