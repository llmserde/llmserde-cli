#!/usr/bin/env python3
"""Synthetic Anthropic server-tool CLI journey; no live provider calls."""
import argparse
import http.server
import json
import os
import pathlib
import subprocess
import tempfile
import threading


def execute(binary, args, request_path, body):
    captured = {}
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_POST(self):
            captured.update(json.loads(self.rfile.read(int(self.headers['Content-Length']))))
            self.send_response(200)
            self.send_header('Content-Type', 'text/event-stream' if args[0] == 'stream' else 'application/json')
            payload = body.encode()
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
            result = subprocess.run([binary, *args, '--provider', 'anthropic', '--request', str(request_path),
                                     '--api-key-env', 'ANTHROPIC_FIXTURE_KEY', '--timeout', '3',
                                     '--base-url', f'http://127.0.0.1:{server.server_port}'],
                                    capture_output=True, text=True, timeout=10,
                                    env={**os.environ, 'ANTHROPIC_FIXTURE_KEY': 'synthetic-key'})
            return result, captured
        finally:
            thread.join(6)
            assert not thread.is_alive()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary')
    options = parser.parse_args()
    tools = [{'type': 'web_search_20250305', 'name': 'web_search', 'max_uses': 1}]
    server_start = {'type': 'content_block_start', 'index': 0,
                    'content_block': {'type': 'server_tool_use', 'id': 'srv_fixture', 'name': 'web_search',
                                      'input': {}, 'future_field': {'preserve': True}}}
    result_start = {'type': 'content_block_start', 'index': 1,
                    'content_block': {'type': 'web_search_tool_result', 'tool_use_id': 'srv_fixture',
                                      'content': [{'type': 'web_search_result', 'url': 'https://example.invalid',
                                                   'title': 'synthetic', 'encrypted_content': 'opaque',
                                                   'future_field': [1, 2]}]}}
    frames = [
        {'type': 'message_start', 'message': {'id': 'msg_fixture', 'type': 'message', 'role': 'assistant',
                                            'model': 'fixture', 'content': [], 'usage': {'input_tokens': 2, 'output_tokens': 0}}},
        server_start,
        {'type': 'content_block_delta', 'index': 0, 'delta': {'type': 'input_json_delta', 'partial_json': '{"query":"synthetic"}'}},
        {'type': 'content_block_stop', 'index': 0}, result_start,
        {'type': 'content_block_stop', 'index': 1},
        {'type': 'content_block_start', 'index': 2, 'content_block': {'type': 'text', 'text': ''}},
        {'type': 'content_block_delta', 'index': 2, 'delta': {'type': 'text_delta', 'text': 'answer'}},
        {'type': 'content_block_stop', 'index': 2},
        {'type': 'message_delta', 'delta': {'stop_reason': 'end_turn'}, 'usage': {'output_tokens': 3}},
        {'type': 'message_stop'},
    ]
    stream_body = ''.join('event: ' + frame['type'] + '\ndata: ' + json.dumps(frame) + '\n\n' for frame in frames)
    content = [dict(server_start['content_block'], input={'query': 'synthetic'}),
               result_start['content_block'], {'type': 'text', 'text': 'answer', 'future_field': 'retained'}]
    response = {'id': 'msg_fixture', 'type': 'message', 'role': 'assistant', 'model': 'fixture',
                'content': content, 'stop_reason': 'end_turn', 'usage': {'input_tokens': 2, 'output_tokens': 3}}
    failures = []
    with tempfile.TemporaryDirectory() as temporary:
        request_path = pathlib.Path(temporary) / 'request.json'
        request_path.write_text(json.dumps({'model': 'fixture', 'messages': [{'role': 'user', 'content': 'ping'}],
                                           'anthropic_tools': tools}))
        for args, body in [(['stream', '--json'], stream_body), (['stream'], stream_body),
                           (['chat', '--format', 'canonical'], json.dumps(response))]:
            result, sent = execute(options.binary, args, request_path, body)
            try:
                assert result.returncode == 0 and not result.stderr
                assert sent.get('tools') == tools and 'anthropic_tools' not in sent
                if args == ['stream', '--json']:
                    chunks = [json.loads(line) for line in result.stdout.splitlines()]
                    deltas = [choice['delta'] for chunk in chunks for choice in chunk['choices']]
                    events = [delta['anthropic_event'] for delta in deltas if 'anthropic_event' in delta]
                    assert server_start in events and result_start in events
                    assert frames[2] in events
                    assert ''.join(delta.get('content', '') for delta in deltas) == 'answer'
                    assert all(not delta.get('tool_calls') for delta in deltas), 'server tools became caller calls'
                elif args == ['stream']:
                    assert result.stdout == 'answer\n'
                else:
                    message = json.loads(result.stdout)['choices'][0]['message']
                    assert message['anthropic_content'] == content
                    assert not message.get('tool_calls'), 'server tools became caller calls'
            except (AssertionError, KeyError, ValueError) as error:
                failures.append({'mode': args, 'exit': result.returncode, 'stdout': result.stdout,
                                 'stderr': result.stderr, 'sent': sent, 'check': str(error)})
    if failures:
        print(json.dumps(failures, indent=2))
        raise SystemExit(1)
    print('PASS 3 installed Anthropic protocol-retention checks; synthetic loopback only')


if __name__ == '__main__':
    main()
