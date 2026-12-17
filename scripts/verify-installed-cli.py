#!/usr/bin/env python3
"""Offline/loopback consumer checks. Pass an installed llmserde-cli executable.

No source imports, model account, API spending, or third-party Python packages.
The synthetic HTTP cases test CLI transport/lifecycle behavior, not live support.
"""
import argparse
import os
import json
import pathlib
import sys
import subprocess
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer


def run(binary, args, text=None, env=None):
    return subprocess.run([binary, *args], input=text, text=True, capture_output=True, timeout=10, env=env)


def model(binary, body, args, status=200, provider="openai-compatible"):
    class Handler(BaseHTTPRequestHandler):
        def do_POST(self):
            assert self.path == '/chat/completions'
            request = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
            assert request['model'] == 'fixture'
            self.send_response(status)
            self.send_header('Content-Type', 'text/event-stream' if args[0] == 'stream' else 'application/json')
            payload = body.encode()
            self.send_header('Content-Length', str(len(payload)))
            self.end_headers()
            try:
                self.wfile.write(payload)
            except (BrokenPipeError, ConnectionResetError):
                assert len(payload) > 16 * 1024 * 1024, 'unexpected early disconnect'

        def log_message(self, *_):
            pass
    with HTTPServer(('127.0.0.1', 0), Handler) as server:
        server.timeout = 5
        thread = threading.Thread(target=server.handle_request)
        thread.start()
        try:
            return run(binary, [*args, '--provider', provider, '--model', 'fixture',
                                '--base-url', f'http://127.0.0.1:{server.server_port}',
                                '--timeout', '3', '--api-key-env', 'LLMSERDE_FIXTURE_KEY', 'ping'], env={**os.environ,'LLMSERDE_FIXTURE_KEY':'synthetic-fixture-only'})
        finally:
            thread.join(6)
            assert not thread.is_alive(), 'fixture server did not terminate'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary')
    parser.add_argument('--parsing-only', action='store_true')
    options = parser.parse_args()
    help_result = run(options.binary, ['--help'])
    assert help_result.returncode == 0 and not help_result.stderr
    assert 'sanitize' in help_result.stdout and 'validate' in help_result.stdout
    count = 1
    for text, code in [('{"a":1}', 0), ('{"a":1} {"a":2}', 1),
                       ('{"a":1,"a":2}', 1), ('{"a":9007199254740992}', 1),
                       ('{"a":"x', 1), (' ' * (2 * 1024 * 1024 + 1), 1),
                       ('[' * 513 + '0' + ']' * 513, 1)]:
        result = run(options.binary, ['sanitize', '--report'], text)
        assert result.returncode == code, (text, result)
        assert not result.stderr, result.stderr
        envelope = json.loads(result.stdout)
        assert envelope['status'] == ('accepted' if code == 0 else 'rejected')
        assert envelope['report']['preservation']['status'] == 'unknown'
        count += 1
    recovered = run(options.binary, ['sanitize', '--report', '--repair-truncation'], '{"a":"x')
    assert recovered.returncode == 0, recovered
    assert json.loads(recovered.stdout)['report']['disposition'] == 'recovered'
    count += 1
    batch = run(options.binary, ['batch','--max-record-bytes','64'],
                json.dumps({'id':'one','text':'{"a":1}'})+'\n'+'x'*128+'\n'+json.dumps({'text':'{"a":'}))
    assert batch.returncode == 1 and not batch.stderr
    rows = [json.loads(line) for line in batch.stdout.splitlines()]
    assert len(rows) == 3 and rows[0]['result']['value'] == {'a':1}
    assert rows[1]['error']['code'] == 'record_too_large' and rows[2]['result']['status'] == 'rejected'
    count += 1
    preflight = run(options.binary, ['preflight','--provider','qwen','--model','fixture',
        '--base-url','http://127.0.0.1:1/v1','--api-key-env','LLMSERDE_FIXTURE_KEY'],
        env={**os.environ,'LLMSERDE_FIXTURE_KEY':'synthetic-fixture-only'})
    info = json.loads(preflight.stdout)
    assert info['network']=='not_run' and 'synthetic-fixture-only' not in preflight.stdout
    assert preflight.returncode == (2 if options.parsing_only else 0)
    count += 1
    if options.parsing_only:
        assert '\n  chat ' not in help_result.stdout
        print(f'PASS {count} offline parsing checks; model commands absent')
        return
    for url, expected in [
            ('http://user:URL_PASSWORD_SECRET@[invalid/URL_PATH_SECRET?token=URL_QUERY_SECRET', 3),
            ('http://127.0.0.1:0/URL_PATH_SECRET?token=URL_QUERY_SECRET', 3),
            ('http://127.0.0.1:0/URL_PATH_SECRET', 4)]:
        result = run(options.binary, ['chat', '--provider', 'openai-compatible', '--model', 'fixture',
                                     '--base-url', url, '--timeout', '2', 'ping'])
        assert result.returncode == expected and not result.stdout and result.stderr, result
        assert all(secret not in result.stderr for secret in
                   ['URL_PASSWORD_SECRET', 'URL_PATH_SECRET', 'URL_QUERY_SECRET']), result
        count += 1
    for profile in ['qwen','kimi']:
        response=json.dumps({'model':'fixture','choices':[{'index':0,'message':{'role':'assistant','content':'hello'},'finish_reason':'stop'}]})
        result=model(options.binary,response,['chat'],provider=profile)
        assert result.returncode==0 and result.stdout.strip()=='hello', result
        count += 1
    for reason, expected in [('stop', 0), ('length', 4), ('content_filter', 4), (None, 4), ('future_reason', 4)]:
        body = json.dumps({'model': 'fixture', 'choices': [{'index': 0, 'message': {'role': 'assistant', 'content': '{"a":1}'}, 'finish_reason': reason}]})
        result = model(options.binary, body, ['chat', '--sanitize'])
        assert result.returncode == expected, (reason, result)
        if expected:
            assert not result.stdout and result.stderr, result
        else:
            assert json.loads(result.stdout) == {'a': 1} and not result.stderr
        count += 1
    for reason, expected in [('stop', 0), ('length', 4), ('tool_calls', 0)]:
        body = json.dumps({'model': 'fixture', 'choices': [{'index': 0, 'message': {'role': 'assistant', 'content': '{"a":1}'}, 'finish_reason': reason}]})
        result = model(options.binary, body, ['chat', '--format', 'raw'])
        assert result.returncode == expected, (reason, result)
        assert json.loads(result.stdout) == json.loads(body)
        count += 1
    for streaming in [False, True]:
        part = {'content': '{"a":1}', 'refusal': 'fixture refusal'}
        choice = {'index': 0, 'finish_reason': 'stop', 'delta' if streaming else 'message': part}
        body = json.dumps({'model': 'fixture', 'choices': [choice]})
        args = ['stream', '--json'] if streaming else ['chat', '--sanitize']
        result = model(options.binary, f'data: {body}\n\ndata: [DONE]\n\n' if streaming else body, args)
        assert result.returncode == 4, ('refusal', result)
        if streaming:
            assert json.loads(result.stdout)['choices'][0]['delta']['refusal'] == 'fixture refusal'
        else:
            assert not result.stdout
        count += 1
    for reason, expected in [('stop', 0), ('length', 4), (None, 4)]:
        event = json.dumps({'model': 'fixture', 'choices': [{'index': 0, 'delta': {'content': 'partial'}, 'finish_reason': reason}]})
        result = model(options.binary, f'data: {event}\n\ndata: [DONE]\n\n', ['stream', '--json'])
        assert result.returncode == expected, (reason, result)
        assert json.loads(result.stdout)['choices'][0]['delta']['content'] == 'partial'
        count += 1
    result = model(options.binary, 'data: {"model":"fixture","choices":[]}\n\n', ['stream', '--json'])
    assert result.returncode == 4 and 'terminal' in result.stderr, result
    count += 1
    result = model(options.binary, '{"padding":"' + 'x' * (16 * 1024 * 1024) + '"}', ['chat'])
    assert result.returncode == 4 and not result.stdout and 'exceeds' in result.stderr, result
    count += 1
    native_responses = '\n  responses ' in help_result.stdout
    diagnostics = subprocess.run([sys.executable,
        str(pathlib.Path(__file__).with_name('verify-installed-diagnostics.py')), options.binary,
        *(['--responses'] if native_responses else [])], capture_output=True, text=True, timeout=30)
    assert diagnostics.returncode == 0, (diagnostics.stdout, diagnostics.stderr)
    count += 6 if native_responses else 5
    providers = run(options.binary, ['providers'])
    assert providers.returncode == 0, providers
    if any(line.startswith('anthropic ') for line in providers.stdout.splitlines()):
        protocol = subprocess.run([sys.executable,
            str(pathlib.Path(__file__).with_name('verify-installed-anthropic.py')), options.binary],
            capture_output=True, text=True, timeout=30)
        assert protocol.returncode == 0, (protocol.stdout, protocol.stderr)
        count += 3
    if any(line.startswith('ollama-native ') for line in providers.stdout.splitlines()):
        native = subprocess.run([sys.executable,
            str(pathlib.Path(__file__).with_name('verify-ollama-native.py')), options.binary],
            capture_output=True, text=True, timeout=30)
        assert native.returncode == 0, (native.stdout, native.stderr)
        count += len(json.loads(native.stdout)['checks'])
    choices = subprocess.run([sys.executable, str(pathlib.Path(__file__).with_name('verify-stream-choices.py')), options.binary], capture_output=True, text=True, timeout=40)
    assert choices.returncode == 0, (choices.stdout, choices.stderr)
    count += 11
    print(f'PASS {count} offline/loopback checks; live provider checks NOT RUN')


if __name__ == '__main__':
    main()
