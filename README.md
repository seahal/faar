# 🧩 Minimal Rack Application Server (Serverless-Oriented)

A minimal, single-concurrency Rack application server designed for running Rails and other Rack apps in serverless and constrained environments.

---

## ✨ Overview

This project provides a **Rack-compatible application server** optimized for:

- low memory usage
- deterministic request execution
- single-concurrency isolation
- fast startup environments (e.g. serverless)

Unlike Puma, this runtime is designed around **short-lived, isolated request execution** rather than long-running multi-threaded processes.

---

## 🎯 Goals

- **Rack compatibility first**
  - Any Rack app should run (including Rails)

- **Rails compatibility**
  - `config.ru` → `run Rails.application` must work

- **Single-concurrency execution**
  - One request per worker
  - No shared mutable state across requests

- **Low memory footprint**
  - Minimal runtime overhead
  - No unnecessary thread pools or queues

- **Deterministic lifecycle**
  - Each request starts clean
  - Each request ends with explicit cleanup

- **Portable runtime design**
  - Thin platform adapters (Lambda, HTTP, etc.)
  - Core logic is platform-independent

---

## 🚫 Non-Goals

- Not a web framework (no routing DSL)
- Not a replacement for Rails
- Not optimized for maximum throughput
- Not designed for long-lived connections (WebSocket, SSE-heavy workloads)

---

## 🧠 Architecture


Platform Adapter (Lambda / HTTP / etc.)
↓
Rack Runtime (this project)
↓
Rack Application (Rails, Sinatra, etc.)


---

## 🔁 Request Lifecycle


receive request
↓
build Rack env
↓
app.call(env)
↓
write response
↓
cleanup (critical)
↓
ready for next request


---

## 🧹 Cleanup Guarantees

Each request must leave **no residual state**.

Typical cleanup includes:

- `Current.reset`
- `I18n.locale` reset
- `Time.zone` reset
- ActiveRecord connection cleanup
- Thread-local storage reset
- closing response body

This ensures **isolation between requests**, even in reused environments.

---

## ⚙️ Execution Model

| Feature | This Runtime | Puma |
|--------|-------------|------|
| Concurrency | Single | Multi-thread |
| Lifecycle | Per-request | Long-lived |
| State | Reset every request | Shared |
| Isolation | Strong | Weak |
| Memory predictability | High | Medium |

---

## 🚀 Rails Usage

Standard Rack entrypoint:

```ruby
# config.ru
run Rails.application

No special adapter required.

📦 Deployment Model

Designed for:

Serverless platforms (AWS Lambda)
Container-based runtimes (Cloud Run)
Constrained environments

Typical artifact:

/
├─ bootstrap
├─ runtime
├─ vendor/bundle
├─ app
└─ config.ru
🔌 Platform Portability

The runtime is designed with a thin adapter layer:

Core Runtime (shared)
  + Adapter (per platform)

This allows:

AWS Lambda (custom runtime)
Cloud Run (HTTP server)
Azure Functions (custom handler)

without changing the Rack execution model.

💡 Design Philosophy

Keep the runtime small.
Keep execution isolated.
Keep behavior predictable.

📌 When to Use This

Use this runtime if you want:

Rails on serverless
predictable memory usage
isolation over throughput
minimal runtime overhead
⚠️ When Not to Use

Avoid if you need:

WebSocket-heavy workloads
long-lived streaming connections
ultra-high throughput via multithreading
in-memory shared state
🧭 Positioning

This project belongs to the same category as Rack application servers such as Puma and Unicorn, but differs in execution model:

A serverless-oriented Rack application server.

🔮 Future Direction
improved Rails boot optimization
memory tuning profiles
platform adapters (Lambda / HTTP / others)
optional worker recycling strategies
