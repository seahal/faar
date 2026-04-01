#!/usr/bin/env ruby

require 'json'
require 'stringio'

begin
  require 'rack'
rescue LoadError => error
  warn "rack is required to load the bridge worker: #{error.message}"
  exit 1
end

module Faar
  class CleanupError < StandardError; end

  class BridgeWorker
    def initialize(config_path)
      @config_path = config_path
      @app = load_app(config_path)
    end

    def run
      STDOUT.sync = true
      STDERR.sync = true

      while (line = STDIN.gets)
        next if line.strip.empty?

        begin
          request = JSON.parse(line)
          response = process_request(request)
          STDOUT.puts(JSON.generate(response))
        rescue CleanupError => error
          STDERR.puts(error.message)
          STDOUT.puts(JSON.generate(error_response(error.message)))
          exit 1
        rescue StandardError => error
          STDERR.puts(error.full_message(highlight: false, order: :top))
          STDOUT.puts(JSON.generate(error_response(error.message)))
        end
      end
    end

    private

    def load_app(config_path)
      builder = Rack::Builder.new
      builder.instance_eval(File.read(config_path), config_path)
      builder.to_app
    end

    def process_request(request)
      env = build_env(request)
      original_current = current_resetter
      original_locale = defined?(I18n) ? I18n.locale : nil
      original_time_zone = defined?(Time) && Time.respond_to?(:zone) ? Time.zone : nil
      body = nil
      status = nil
      headers = nil
      payload = nil

      begin
        status, headers, body = @app.call(env)
        payload = {
          status: status.to_i,
          headers: stringify_headers(headers),
          body_base64: encode_body(body)
        }
      ensure
        cleanup_request(original_current, original_locale, original_time_zone, body)
      end

      payload
    end

    def build_env(request)
      headers = request.fetch('headers', {})
      body_bytes = decode_body(request.fetch('body_base64', ''))

      env = {
        'REQUEST_METHOD' => request.fetch('method'),
        'PATH_INFO' => request.fetch('path_info'),
        'QUERY_STRING' => request.fetch('query_string', ''),
        'SERVER_NAME' => request.fetch('server_name'),
        'SERVER_PORT' => request.fetch('server_port').to_s,
        'rack.url_scheme' => request.fetch('scheme', 'http'),
        'rack.input' => StringIO.new(body_bytes),
        'rack.errors' => STDERR,
        'REMOTE_ADDR' => request.fetch('remote_addr', '127.0.0.1'),
        'SCRIPT_NAME' => '',
        'rack.version' => Rack::VERSION,
        'rack.multithread' => false,
        'rack.multiprocess' => true,
        'rack.run_once' => false,
        'rack.hijack?' => false
      }

      content_type = headers.delete('content-type') || headers.delete('CONTENT_TYPE')
      content_length = headers.delete('content-length') || headers.delete('CONTENT_LENGTH')
      env['CONTENT_TYPE'] = content_type if content_type
      env['CONTENT_LENGTH'] = content_length if content_length

      headers.each do |name, value|
        key = header_key(name)
        env[key] = value
      end

      env
    end

    def stringify_headers(headers)
      headers.each_with_object({}) do |(key, value), output|
        output[key.to_s] = value.to_s
      end
    end

    def encode_body(body)
      chunks = []
      body.each do |chunk|
        chunks << chunk.to_s.b
      end
      [chunks.join].pack('m0')
    end

    def cleanup_request(original_current, original_locale, original_time_zone, body)
      body.close if body.respond_to?(:close)
      reset_current(original_current)
      reset_i18n(original_locale)
      reset_time_zone(original_time_zone)
      clear_active_record_connections
      clear_thread_locals
    rescue StandardError => error
      raise CleanupError, "request cleanup failed: #{error.message}"
    end

    def current_resetter
      if Object.const_defined?(:Current)
        Current
      end
    end

    def reset_current(current_class)
      return unless current_class

      if current_class.respond_to?(:reset)
        current_class.reset
      elsif current_class.respond_to?(:reset_all)
        current_class.reset_all
      end
    end

    def reset_i18n(locale)
      return unless defined?(I18n)
      return unless I18n.respond_to?(:locale=)

      I18n.locale = locale
    end

    def reset_time_zone(time_zone)
      return unless defined?(Time) && Time.respond_to?(:zone=)

      Time.zone = time_zone
    end

    def clear_active_record_connections
      return unless defined?(ActiveRecord::Base)

      if ActiveRecord::Base.respond_to?(:clear_active_connections!)
        ActiveRecord::Base.clear_active_connections!
      end
      if ActiveRecord::Base.respond_to?(:clear_all_connections!)
        ActiveRecord::Base.clear_all_connections!
      end
    end

    def clear_thread_locals
      Thread.current.keys.each { |key| Thread.current[key] = nil }
      Thread.current.thread_variables.each { |key| Thread.current.thread_variable_set(key, nil) }
    end

    def header_key(name)
      canonical = name.to_s.downcase.tr('-', '_').upcase
      if canonical == 'CONTENT_TYPE' || canonical == 'CONTENT_LENGTH'
        canonical
      else
        "HTTP_#{canonical}"
      end
    end

    def error_response(message)
      {
        status: 500,
        headers: {
          'content-type' => 'text/plain; charset=utf-8'
        },
        body_base64: [message.to_s.b].pack('m0')
      }
    end

    def decode_body(encoded)
      encoded.to_s.unpack1('m0') || ''.b
    end
  end
end

if $PROGRAM_NAME == __FILE__
  config_path = ARGV.fetch(0, 'config.ru')
  Faar::BridgeWorker.new(config_path).run
end
