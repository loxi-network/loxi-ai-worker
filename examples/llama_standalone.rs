//! Explicit, local synthetic-prompt codec smoke. Not a Worker, SDK invocation,
//! data authorization, runtime supervisor, or distributed execution.
use loxi_ai_worker::{
    ai, core::*, decode_inference, encode_inference, DecodedText, InputBundle, ModelBinding,
    RuntimeKind,
};
use std::io::Read;
fn fixture() -> (ModelBinding, ai::TaskParameters, TaskRequest) {
    let selector = "qwen2.5-0.5b-instruct-q4_k_m";
    let artifact_hex = "74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db";
    let version = format!("sha256:{artifact_hex}");
    let quant = "gguf-file-type:15";
    let runtime_version="0.9.0 (build 12110, commit cd959bae9);sha256:9be695fe81e195f35e9d1397d5c4a9946b710b83015ec0dd24ce35eee163a8d1;cpu;threads:2";
    let mut artifact = [0; 32];
    for (i, b) in artifact.iter_mut().enumerate() {
        *b = u8::from_str_radix(&artifact_hex[i * 2..i * 2 + 2], 16).unwrap();
    }
    let label = |f, s| Some(ai::LabelField::commitment(f, s).unwrap());
    let p = ai::ProfileDescriptor {
        declaration: ai::ModelDeclaration {
            selector: label(ai::LabelField::Selector, selector),
            artifact: Some(Digest(artifact)),
            version: label(ai::LabelField::Version, &version),
            quantization: label(ai::LabelField::Quantization, quant),
            runtime: label(ai::LabelField::Runtime, "llama.cpp"),
            runtime_version: label(ai::LabelField::RuntimeVersion, runtime_version),
            context_tokens: Some(2048),
            input_modalities: Some(List(vec![ai::Modality::Text])),
            output_modalities: Some(List(vec![ai::Modality::Text])),
            operations: Some(List(vec![ai::Operation::Llm])),
            ..Default::default()
        },
    };
    let model = ModelBinding::new(
        p,
        selector.into(),
        RuntimeKind::LlamaCpp,
        version,
        quant.into(),
        runtime_version.into(),
    )
    .unwrap();
    let params = ai::TaskParameters {
        objective: ai::Instruction::new("Compute 7 + 5. Return only the number.").unwrap(),
        expected_result: None,
        parameters: ai::Parameters::Llm {
            max_output_tokens: 16,
        },
        inputs: List(vec![]),
        outputs: List(vec![ai::OutputSpec {
            kind: ai::OutputKind::Text,
            format: ai::PayloadFormat::TextPlain,
            max_bytes: 64,
        }]),
        required_capabilities: List(vec![]),
    };
    let task = TaskRequest {
        key: IdempotencyKey {
            domain: Name::new("ai").unwrap(),
            owner: Owner {
                authority: AuthorityId([1; 16]),
                kind: OwnerKind::Client,
                subject: OwnerId([2; 16]),
            },
            request: RequestId([3; 16]),
        },
        requirement: Requirement {
            operation: ai::Operation::Llm.qualified(),
            profile: model.reference().unwrap(),
            required: params.required_ids().unwrap(),
            affinities: List(vec![]),
            resources: ResourceBounds {
                minimum: List(vec![ResourceAmount {
                    kind: ResourceKind::Cpu,
                    unit: Unit::Millicores,
                    amount: 1000,
                }]),
            },
            inputs: List(vec![]),
            parameters: Some(params.reference(Digest([4; 32])).unwrap()),
            window: Validity {
                issued_ms: 1,
                expires_ms: 60_001,
            },
            policy: ExecutionPolicy {
                retry: RetryPolicy::Never,
                payment: PaymentPolicy::FreeOnly,
                max_runtime_ms: 5000,
            },
        },
    };
    (model, params, task)
}
fn require_smoke_response(
    model: &ModelBinding,
    params: &ai::TaskParameters,
    raw: &[u8],
) -> DecodedText {
    let r = decode_inference(model, params, raw).expect("bounded exact runtime response");
    assert_eq!(
        r.status(),
        ai::ResultStatus::Completed,
        "synthetic arithmetic smoke must complete"
    );
    assert_eq!(r.text().trim(), "12", "synthetic arithmetic smoke");
    r
}
fn main() {
    let (model, params, task) = fixture();
    match std::env::args().nth(1).as_deref() {
        Some("request") => {
            let (_, r) = encode_inference(
                &model,
                &task,
                &InputBundle {
                    parameters: ai::encode(&params).unwrap(),
                    inputs: vec![],
                },
            )
            .unwrap();
            println!("{}", std::str::from_utf8(r.body()).unwrap());
        }
        Some("response") => {
            let mut raw = vec![];
            std::io::stdin()
                .take((loxi_ai_worker::MAX_RUNTIME_FRAME + 1) as u64)
                .read_to_end(&mut raw)
                .unwrap();
            let r = require_smoke_response(&model, &params, &raw);
            println!("standalone text=12; status={:?}; prompt_tokens={}; output_tokens={}; no TPS/TTFT claimed",r.status(),r.prompt_tokens(),r.output_tokens());
        }
        _ => panic!("standalone codec only: request or response"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_smoke_requires_completed_and_exact_arithmetic() {
        let (model, params, _) = fixture();
        let frame = |finish: &str, text: &str| {
            serde_json::to_vec(&serde_json::json!({
                "id": "synthetic", "object": "chat.completion", "model": model.selector(),
                "choices": [{"index": 0, "message": {"role": "assistant", "content": text},
                             "finish_reason": finish}],
                "usage": {"prompt_tokens": 20, "completion_tokens": 2}
            }))
            .unwrap()
        };
        let r = require_smoke_response(&model, &params, &frame("stop", "12"));
        assert_eq!(r.status(), ai::ResultStatus::Completed);
        for (finish, text) in [
            ("length", "12"),
            ("stop", "The result of 7 + 5 is 12."),
            ("stop", "13"),
        ] {
            assert!(std::panic::catch_unwind(|| {
                require_smoke_response(&model, &params, &frame(finish, text))
            })
            .is_err());
        }
    }
}
