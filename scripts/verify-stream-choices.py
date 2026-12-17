#!/usr/bin/env python3
"""Installed CLI: text selects index zero; JSON retains every alternative."""
import importlib.util,json,sys
from pathlib import Path
spec=importlib.util.spec_from_file_location('installed',Path(__file__).with_name('verify-installed-cli.py'))
v=importlib.util.module_from_spec(spec);spec.loader.exec_module(v)
def c(i,text,finish=None,refusal=None):
 d={'content':text}
 if refusal is not None:d['refusal']=refusal
 return {'index':i,'delta':d,'finish_reason':finish}
cases=[
 [[c(0,'Alpha ')],[c(0,'one','stop')]],
 [[c(0,'Alpha '),c(1,'Beta ')],[c(1,'two','length'),c(0,'one','stop')]],
 [[c(0,'Alpha ')],[c(1,'Beta ')],[],[c(0,'one','stop')],[c(1,'two','length','refused')]],
 [[c(1,'Beta '),c(0,'Alpha ')],[c(0,'one','stop'),c(1,'two','stop')]],
]
for choices in cases:
 body=''.join('data: '+json.dumps({'model':'fixture','choices':cs, **({'usage':{'prompt_tokens':2,'completion_tokens':2,'total_tokens':4}} if not cs else {})})+'\n\n' for cs in choices)+'data: [DONE]\n\n'
 r=v.model(sys.argv[1],body,['stream'])
 assert (r.returncode,r.stdout,r.stderr)==(0,'Alpha one\n',''),r
 r=v.model(sys.argv[1],body,['stream','--json'])
 rows=[json.loads(line) for line in r.stdout.splitlines()]
 assert [[x['index'] for x in row['choices']] for row in rows]==[[x['index'] for x in cs] for cs in choices]
 assert r.returncode==(4 if any(c['finish_reason']=='length' for cs in choices for c in cs) else 0),r
for choices in [[[c(1,'secondary','stop')]],[[c(0,'partial','length'),c(1,'ok','stop')]],[[c(0,'', 'stop','refusal'),c(1,'ok','stop')]]]:
 body=''.join('data: '+json.dumps({'model':'fixture','choices':cs})+'\n\n' for cs in choices)+'data: [DONE]\n\n'
 r=v.model(sys.argv[1],body,['stream'])
 assert r.returncode==4 and 'model stream has no successful completion' in r.stderr,r
print('PASS 11 installed multi-choice rendering/lifecycle checks')
