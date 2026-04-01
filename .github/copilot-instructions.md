# Copilot Instructions for this Repository

## Project snapshot

This repository is a **minimal Rack application server** aimed at serverless and other constrained environments. The core idea is:

`platform adapter -> Rack runtime -> Rack application`

The runtime is designed for **single-concurrency execution**, **low memory usage**, and **deterministic request cleanup** rather than maximum throughput.

The intended architecture is split into three layers:

- **Core runtime** in Rust or a similarly minimal system layer
- **Platform adapters** for translating host input/output into a normalized request/response format
- **Rack bridge** in Ruby for building the Rack env, calling `app.call(env)`, and performing strict cleanup

## Build, test, and lint

This checkout does not currently include repository-specific build, test, or lint commands. There is no `package.json`, `Gemfile`, `Rakefile`, or similar task entrypoint in the current tree.

If command files are added later, document the exact commands here, including the single-test form.

## Architecture to preserve

- **Rack compatibility is the top priority.** The runtime should work with any Rack app, including Rails.
- **Rails should use the standard Rack boot path.** The README explicitly expects `config.ru` to use `run Rails.application`.
- **Execution is request-scoped.** The lifecycle is: receive request -> build Rack env -> call Rack app -> return response -> cleanup all request state.
- **Cleanup is part of correctness.** After each request, reset `Current` when defined, reset `I18n.locale`, reset `Time.zone`, clear ActiveRecord connections, clear thread-local variables, and close the response body if needed.
- **Platform-specific concerns belong in thin adapters.** Adapters should translate incoming platform requests into a normalized `RequestEnvelope`, call the core runtime, then convert the `ResponseEnvelope` back to platform output.
- **The Rack bridge owns env translation.** It should convert `RequestEnvelope` to Rack env and keep Rack-specific details out of the core runtime.
- **Single worker means single request.** No thread pool, no shared mutable state, and at most a very small bounded queue if one is introduced later.
- **Long-lived, stateful workloads are out of scope.** The project is not aiming at WebSocket-heavy or SSE-heavy use cases.
- **Rack env completeness matters.** Ensure `REQUEST_METHOD`, `PATH_INFO`, `QUERY_STRING`, `SERVER_NAME`, `SERVER_PORT`, `rack.url_scheme`, `rack.input`, `rack.errors`, `HTTP_*` headers, `CONTENT_TYPE`, `CONTENT_LENGTH`, and `REMOTE_ADDR` are provided correctly.

## Key conventions

- Favor **predictable isolation** over shared mutable state.
- Keep the runtime **small and thin**; do not pull platform concerns into the core Rack execution path.
- Treat **cleanup as mandatory**, not optional defensive code.
- Preserve the README’s framing: this is a **serverless-oriented Rack server**, not a web framework and not a Puma replacement.
- When adding examples or docs, keep terminology aligned with the existing README vocabulary: *adapter*, *runtime*, *Rack app*, *request lifecycle*, and *cleanup*.
- Prefer minimal `RequestEnvelope` and `ResponseEnvelope` shapes that can be shared across adapters.
- Avoid Rails-specific shortcuts unless they are necessary to preserve standard Rack behavior.
- Keep the implementation explicit and deterministic; do not hide request state in globals or thread-local caches.
