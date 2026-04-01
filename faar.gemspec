# frozen_string_literal: true

require_relative "lib/faar/version"

Gem::Specification.new do |spec|
  spec.name = "faar"
  spec.version = Faar::VERSION
  spec.summary = "Minimal single-concurrency Rack application server"
  spec.description = "A serverless-oriented Rack application server with a Rust core and Ruby Rack bridge."
  spec.authors = ["Seahal"]
  spec.email = []
  spec.homepage = "https://github.com/seahal/faar"
  spec.license = "MIT"
  spec.required_ruby_version = ">= 3.1"

  spec.files = Dir.chdir(__dir__) do
    Dir.glob("{README.md,LICENSE,bootstrap,Cargo.toml,Cargo.lock,src/**/*,lib/**/*,exe/**/*}")
       .select { |file| File.file?(file) }
  end
  spec.bindir = "exe"
  spec.executables = ["faar-http", "faar-lambda"]
  spec.require_paths = ["lib"]

  spec.metadata = {
    "source_code_uri" => "https://github.com/seahal/faar",
    "bug_tracker_uri" => "https://github.com/seahal/faar/issues"
  }
end
