#!/usr/bin/env python3
"""Exercise an installed CLI. Loopback by default; --model opts into local inference.
No downloads, cloud requests, tool execution or automatic retry.
"""
import argparse
import hashlib
import http.server
import json
import pathlib
import subprocess
import tempfile
import threading
import urllib.request

p = argparse.ArgumentParser(description=__doc__)
p.add_argument('binary', type=pathlib.Path)
p.add_argument('--model', help='Already installed local model; enables real localhost:11434 calls')
a = p.parse_args()
binary = a.binary.resolve()
results = []

def invoke(args, expected=0, text=None):
    r = subprocess.run([str(binary), *args], input=text, capture_output=True, text=True, timeout=180)
    assert r.returncode == expected, (args, r.returncode, r.stderr)
    results.append({'args': args, 'exit': r.returncode, 'stdout': r.stdout, 'stderr': r.stderr})
    return r.stdout

with tempfile.TemporaryDirectory(prefix='llmserde-ollama-') as tmp:
    request = pathlib.Path(tmp) / 'request.json'
    body = {'model': a.model or 'loopback', 'messages': [{'role': 'user', 'content': 'Return exactly this JSON object: {"local":true}'}], 'think': False, 'temperature': 0, 'max_tokens': 128, 'format': {'type':'object','properties':{'local':{'type':'boolean'}},'required':['local'],'additionalProperties':False}}
    request.write_text(json.dumps(body))
    if a.model:
        # Deliberately only loopback, no proxy, model must already exist.
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        def get(path):
            with opener.open('http://127.0.0.1:11434'+path, timeout=3) as r:
                return json.load(r)
        tags, version = get('/api/tags'), get('/api/version')
        selected = next((m for m in tags['models'] if m['name'] == a.model), None)
        assert selected is not None, 'model not installed; this verifier never downloads models'
        endpoint = 'http://127.0.0.1:11434'
        identity = {'kind':'local-model', 'server':version, 'model':selected}
        server = None
    else:
        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(self, *args): pass
            def do_POST(self):
                incoming = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
                assert self.path == '/api/chat'
                assert incoming['options']['num_predict'] == 128
                assert incoming['options']['temperature'] == 0
                assert incoming['format'] == body['format']
                assert 'max_tokens' not in incoming
                if self.server.mode == 'error':
                    wire = b'{"error":"synthetic failure"}\n{"done":true}\n'
                elif self.server.mode == 'incomplete':
                    wire = b'{"message":{"content":"{}"},"done":false}\n'
                elif incoming['stream']:
                    wire = b'{"model":"loopback","message":{"content":"{\\"local\\":true}"},"done":false}\n{"model":"loopback","done":true,"done_reason":"stop"}\n'
                else:
                    wire = b'{"model":"loopback","message":{"role":"assistant","content":"{\\"local\\":true}"},"done":true,"done_reason":"stop"}'
                self.send_response(200)
                self.send_header('Content-Length', str(len(wire)))
                self.end_headers()
                self.wfile.write(wire)
        server = http.server.HTTPServer(('127.0.0.1',0),Handler)
        server.mode = 'complete'
        threading.Thread(target=server.serve_forever,daemon=True).start()
        endpoint = 'http://127.0.0.1:'+str(server.server_port)
        identity = {'kind':'synthetic-loopback', 'deployment':'not_run'}
    args = ['--provider','ollama-native','--base-url',endpoint,'--request',str(request),'--timeout','120']
    invoke(['preflight','--provider','ollama-native','--base-url',endpoint,'--model',body['model']])
    raw = json.loads(invoke(['chat',*args,'--format','raw']))
    assert raw['done'] is True and raw.get('done_reason','stop') == 'stop'
    envelope = json.loads(invoke(['sanitize','--report'],text=raw['message']['content']))
    assert envelope['value'] == {'local':True}, envelope
    chunks = [json.loads(line) for line in invoke(['stream',*args,'--json']).splitlines()]
    content = ''.join(choice.get('delta',{}).get('content') or '' for chunk in chunks for choice in chunk['choices'])
    assert json.loads(content) == {'local':True}
    if server:
        for mode in ['error','incomplete']:
            server.mode=mode
            invoke(['stream',*args,'--json'],expected=4)
        server.shutdown()
print(json.dumps({'binary_sha256':hashlib.sha256(binary.read_bytes()).hexdigest(),'identity':identity,'checks':results},indent=2))
