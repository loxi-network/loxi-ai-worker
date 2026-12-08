# LOXI AI Worker V1

AI Worker domain bindings over the pinned Core, AI contracts and Worker SDK.
Native text-only llama.cpp and Ollama protocol adapters with mandatory trusted
host custody, authenticated live/data gates and independent stop/receipt
authority. WebLLM execution remains unavailable pending LOXI-41.

See [AI Worker V1](docs/AI-WORKER-V1.md) for API, trust boundaries, migration,
reproducible tests and the local standalone model smoke result.

LOXI-40 B2 adds a separate no-listener local execution boundary with
mandatory durable custody, independent authorization and stop/disposition
gates. No actual native launch adapter is supplied. See
[Local Runtime V1](docs/LOCAL-RUNTIME-V1.md).
