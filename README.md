# faar

`faar` is a minimal, single-concurrency Rack application server for serverless-style execution.

It is built around three explicit layers:

`platform adapter -> core runtime -> Ruby Rack bridge`

The goal is predictable request isolation, low memory overhead, and standard Rack compatibility for apps such as Rails.

## What it does

- Executes one request at a time
- Loads a Rack app from `config.ru`
- Converts requests into Rack env hashes
- Cleans up request state after every request
- Supports a local HTTP adapter and an AWS Lambda-style custom runtime adapter

## Repository layout

- `src/` - Rust core runtime and adapter binaries
- `lib/` - Ruby gem entrypoints and Rack bridge
- `exe/` - gem executables for launching the server
- `faar.gemspec` - gem metadata for publishing

## Architecture

### Core runtime

The Rust runtime owns:

- worker lifecycle
- request dispatch
- timeout handling
- single-concurrency enforcement

### Ruby Rack bridge

The Ruby bridge owns:

- `RequestEnvelope -> Rack env`
- `app.call(env)`
- response collection
- strict cleanup after each request

Cleanup includes:

- `Current.reset` when defined
- `I18n.locale` restore
- `Time.zone` restore
- ActiveRecord connection cleanup
- thread-local cleanup
- response body closing

### Platform adapters

Adapters translate host-specific input into a normalized envelope and hand it to the core runtime.

- `faar-http` for local HTTP use
- `faar-lambda` for Lambda custom runtime execution

## Build

```bash
cargo build --release
```

## Run locally

Set `FAAR_CONFIG_RU` to the Rack entrypoint and start the HTTP adapter:

```bash
FAAR_CONFIG_RU=config.ru cargo run --bin faar-http
```

The server listens on `127.0.0.1:3000` by default.

## Example `config.ru`

```ruby
run lambda { |_env| [200, { "content-type" => "text/plain" }, ["hello from rack"]] }
```

Rails apps should use the standard Rack boot path:

```ruby
require_relative "config/environment"
run Rails.application
```

## AWS Lambda

The repository includes a `bootstrap` entrypoint that launches the Lambda adapter binary:

```bash
./bootstrap
```

Package the compiled release binary with the bootstrap script in your Lambda artifact.

## Publishing as a Ruby gem

To publish this project as a gem, you need:

- a `.gemspec` with name, version, summary, homepage, license, authors, and `require_paths`
- code under `lib/` so `require "faar"` works
- executable wrappers under `exe/` if you want `bundle exec faar-http`
- a version constant in `lib/faar/version.rb`
- a release strategy for the Rust binaries, either prebuilt artifacts or a build step during install
- CI that runs `gem build` and your verification tests

Rails apps can then depend on the gem in the normal way and keep the standard `config.ru` boot path:

```ruby
run Rails.application
```

## Notes

- This project is intentionally not a framework.
- It does not implement WebSockets or multi-threaded request processing.
- The focus is isolation and determinism over throughput.
