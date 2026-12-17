#!/usr/bin/env python3
"""Loopback-only CLI diagnostics/refusal checks; accepts an installed binary."""
import argparse
import http.server
import json
import os
import pathlib
import subprocess
import tempfile
import threading


def execute(binary, args, payload, status=200):
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_POST(self):
            self.rfile.read(int(self.headers['Content-Length']))
            self.send_response(status)
            self.send_header('Content-Type', 'text/event-stream' if args[0] == 'stream' else 'application/json')
            self.send_header('Content-Length', str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

        def log_message(self, *_):
            pass
    with http.server.HTTPServer(('127.0.0.1', 0), Handler) as server:
        server.timeout = 5
        thread = threading.Thread(target=server.handle_request)
        thread.start()
        try:
            options = ['--base-url', f'http://127.0.0.1:{server.server_port}']
            if args[0] != 'responses':
                options += ['--provider', 'openai-compatible', '--model', 'fixture', 'ping']
            return subprocess.run([binary, *args, *options], text=True, capture_output=True,
                                  timeout=10, env={**os.environ, 'DIAGNOSTIC_TEST_KEY': 'fixture-key'})
        finally:
            thread.join(6)
            assert not thread.is_alive()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary')
    parser.add_argument('--responses', action='store_true')
    args = parser.parse_args()
    failures = []
    count = 0

    def check(name, passed, result):
        nonlocal count
        count += 1
        if not passed:
            failures.append({'case': name, 'exit': result.returncode,
                             'stdout': result.stdout, 'stderr': result.stderr})

    result = subprocess.run([args.binary, 'BAD\u202eTXT\u009b2J'],
                            capture_output=True, text=True, timeout=10)
    check('argument_error_controls', result.returncode == 2 and not result.stdout
          and all(c not in result.stderr for c in ['\u202e', '\u009b']), result)
    controls = 'sentinel\x1b[2J\x1b]0;title\x07\rforged\u009b2J\u202eabc'
    commands = [['chat']]
    with tempfile.TemporaryDirectory() as temporary:
        request = pathlib.Path(temporary) / 'request.json'
        request.write_text(json.dumps({'model': 'fixture', 'input': 'ping'}))
        if args.responses:
            commands.append(['responses', '--request', str(request), '--api-key-env', 'DIAGNOSTIC_TEST_KEY'])
        for command in commands:
            result = execute(args.binary, command, controls.encode(), 400)
            check(command[0] + '_human_error_controls', result.returncode == 4
                  and not result.stdout and '400' in result.stderr and 'sentinel' not in result.stderr
                  and all(c not in result.stderr for c in ['\x1b', '\x07', '\r', '\u009b', '\u202e']), result)

    body = {'model': 'fixture', 'choices': [{'index': 0, 'message': {'role': 'assistant', 'content': controls}, 'finish_reason': 'stop'}]}
    result = execute(args.binary, ['chat', '--format', 'raw'], json.dumps(body).encode())
    check('raw_json_value_preserves_controls', result.returncode == 0 and not result.stderr
          and json.loads(result.stdout) == body, result)

    frames = [{'model': 'fixture', 'choices': [{'index': 0, 'delta': {'refusal': 'policy refusal'}, 'finish_reason': None}]},
              {'model': 'fixture', 'choices': [{'index': 0, 'delta': {}, 'finish_reason': 'stop'}]}]
    payload = (''.join('data: ' + json.dumps(frame) + '\n\n' for frame in frames) + 'data: [DONE]\n\n').encode()
    for json_mode in [False, True]:
        result = execute(args.binary, ['stream', *(['--json'] if json_mode else [])], payload)
        preserved = any(chunk['choices'][0]['delta'].get('refusal') == 'policy refusal'
                        for chunk in map(json.loads, result.stdout.splitlines())) if json_mode else not result.stdout
        check('refusal_only_json' if json_mode else 'refusal_only_text',
              result.returncode == 4 and result.stderr and preserved, result)
    if failures:
        print(json.dumps(failures, indent=2))
        raise SystemExit(1)
    print(f'PASS {count} installed diagnostics/refusal checks; synthetic loopback only')


if __name__ == '__main__':
    main()
