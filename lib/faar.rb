# frozen_string_literal: true

require_relative "version"

module Faar
  module Paths
    module_function

    def project_root
      File.expand_path("..", __dir__)
    end

    def bridge_worker
      ENV.fetch("FAAR_BRIDGE_SCRIPT") do
        File.join(project_root, "lib", "faar", "bridge_worker.rb")
      end
    end

    def http_binary
      ENV.fetch("FAAR_HTTP_BIN") do
        File.expand_path("../../target/release/faar-http", __dir__)
      end
    end

    def lambda_binary
      ENV.fetch("FAAR_LAMBDA_BIN") do
        File.expand_path("../../target/release/faar-lambda", __dir__)
      end
    end
  end
end
