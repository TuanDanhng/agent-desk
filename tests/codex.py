"""Verify local Codex engine without user credentials or provider calls."""
import json
import os
from pathlib import Path
import queue
import subprocess
import tempfile
import threading
import time
import unittest
import urllib.request

ROOT=Path(__file__).resolve().parents[1]
FAKE=r'''#!/usr/bin/python3
import json,sys,os
if '--version' in sys.argv:print('codex-cli 1.0.0');sys.exit()
if sys.argv[1:3]==['login','status']:print('Logged in',file=sys.stderr);sys.exit()
if 'app-server' in sys.argv:
 for line in sys.stdin:
  request=json.loads(line)
  if request['method']=='initialize': result={}
  elif request['method']=='account/rateLimits/read': result={'rateLimits':{'primary':{'usedPercent':24,'windowDurationMins':300,'resetsAt':1890000000},'secondary':{'usedPercent':0,'windowDurationMins':10080}}}
  elif request['method']=='model/list': result={'data':[{'model':'test-model','displayName':'Test model','supportedReasoningEfforts':[{'reasoningEffort':'high'}],'defaultReasoningEffort':'high'}],'nextCursor':None}
  else: continue
  print(json.dumps({'id':request['id'],'result':result}),flush=True)
 sys.exit()
assert 'exec' in sys.argv and '--json' in sys.argv
assert '--dangerously-bypass-approvals-and-sandbox' not in sys.argv
prompt=sys.stdin.read();assert prompt.strip() and prompt not in sys.argv
with open(os.environ['CODEX_TEST_CALLS'],'a') as f:f.write(json.dumps({'args':sys.argv,'prompt':prompt})+'\n')
for e in [
 {'type':'thread.started','thread_id':'11111111-1111-4111-8111-111111111111'},
 {'type':'item.completed','item':{'id':'m1','type':'agent_message','text':'Xin chào Codex 🧪'}},
 {'type':'turn.completed','usage':{'input_tokens':1,'output_tokens':1}}
]:print(json.dumps(e),flush=True)
'''
class CodexTest(unittest.TestCase):
 def test_local_model_and_resume(self):
  with tempfile.TemporaryDirectory() as directory:
   root=Path(directory);cli=root/'codex';cli.write_text(FAKE);cli.chmod(0o700)
   env=dict(os.environ,AGENT_DESK_CODEX_BIN=str(cli),AGENT_DESK_CREDENTIAL_STORE='environment',AGENT_DESK_DATA=str(root/'data'),AGENT_DESK_PORT='0',CODEX_TEST_CALLS=str(root/'calls'))
   proc=subprocess.Popen([str(ROOT/'target/debug/agent-desk')],env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
   try:
    ready=queue.Queue();threading.Thread(target=lambda:ready.put(proc.stdout.readline()),daemon=True).start()
    address,token=ready.get(timeout=15).strip().split('=',1)[1].split('/#token=')
    def api(path,method='GET',data=None):
     req=urllib.request.Request(address+'/api/'+path,method=method,data=None if data is None else json.dumps(data).encode(),headers={'Authorization':'Bearer '+token,'Content-Type':'application/json'})
     with urllib.request.urlopen(req,timeout=15) as response:return json.load(response)
    self.assertTrue(api('codex/status')['installed'])
    self.assertTrue(api('codex/status')['authenticated'])
    self.assertEqual(api('codex/quota'), [
     {'label':'5-hour window','remaining':76,'resets_at':1890000000},
     {'label':'Weekly window','remaining':100,'resets_at':None},
    ])
    p=api('projects','POST',{'path':directory});s=api('tasks','POST',{'project_id':p['id'],'title':'Codex'})['session']['id']
    for index in range(2):
     api(f'sessions/{s}/send','POST',{'prompt':'Hello '+str(index),'engine':'codex','model':'test-model','effort':'high'})
     deadline=time.monotonic()+15
     while True:
      events=api(f'sessions/{s}/events')
      if any(e['kind']=='error' for e in events):self.fail(str(events))
      if sum(e['kind']=='done' for e in events)==index+1:break
      self.assertLess(time.monotonic(),deadline);threading.Event().wait(.05)
     threading.Event().wait(.1)
    calls=[json.loads(line) for line in (root/'calls').read_text().splitlines()]
    self.assertEqual(len(calls),2);self.assertIn('resume',calls[1]['args'])
    self.assertTrue(any(a=='test-model' for a in calls[0]['args']))
    self.assertIn('model_reasoning_effort="high"',calls[0]['args'])
    self.assertEqual(api('state')['sessions'][0]['effort'],'high')
    self.assertEqual(api('state')['sessions'][0]['engine_mode'],'codex')
    self.assertEqual(api('providers')['protocol'],'responses')
    self.assertEqual(api('providers')['providers'],[])
   finally:
    proc.terminate();proc.wait(timeout=15);proc.stdout.close();proc.stderr.close()
if __name__=='__main__':unittest.main()
