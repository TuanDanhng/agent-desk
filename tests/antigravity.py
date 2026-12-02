"""HTTP integration for model discovery and ACP using a fake installed agy."""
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
import json,sys
if 'models' in sys.argv:
 print('gemini-test-high\tGemini Test (High)');sys.exit()
if '--version' in sys.argv:
 print('1.0.0');sys.exit()
assert sys.argv[1]=='acp'
def send(value): print(json.dumps(value),flush=True)
for line in sys.stdin:
 m=json.loads(line);method=m.get('method');rid=m.get('id')
 if method=='initialize':send({'jsonrpc':'2.0','id':rid,'result':{'protocolVersion':1,'agentCapabilities':{'loadSession':True},'authMethods':[]}})
 elif method in ('session/new','session/load'):send({'jsonrpc':'2.0','id':rid,'result':{'sessionId':'agy-test-session','models':{'currentModelId':'gemini-test-high','availableModels':[{'modelId':'gemini-test-high','name':'Gemini Test (High)'}]}}})
 elif method=='session/set_model':
  assert m['params']['modelId']=='gemini-test-high'
  send({'jsonrpc':'2.0','id':rid,'result':{}})
 elif method=='session/prompt':
  prompt_id=rid
  send({'jsonrpc':'2.0','id':91,'method':'session/request_permission','params':{'sessionId':'agy-test-session','toolCall':{'toolCallId':'inspect','title':'Inspect project','kind':'read','status':'pending'},'options':[{'optionId':'yes','name':'Allow once','kind':'allow_once'},{'optionId':'no','name':'Reject once','kind':'reject_once'}]}})
 elif rid==91 and 'result' in m:
  assert m['result']['outcome']['outcome'] in ('selected','cancelled')
  send({'jsonrpc':'2.0','method':'session/update','params':{'sessionId':'agy-test-session','update':{'sessionUpdate':'agent_message_chunk','content':{'type':'text','text':'Xin chào ACP'}}}})
  send({'jsonrpc':'2.0','id':prompt_id,'result':{'stopReason':'end_turn'}})
 elif method=='session/cancel':sys.exit()
'''

class AntigravityTest(unittest.TestCase):
 def test_models_permission_and_resume(self):
  with tempfile.TemporaryDirectory() as directory:
   root=Path(directory);binary=root/'agy';binary.write_text(FAKE);binary.chmod(0o700)
   env=dict(os.environ,AGENT_DESK_AGY_BIN=str(binary),AGENT_DESK_CREDENTIAL_STORE='environment',AGENT_DESK_DATA=str(root/'data'),AGENT_DESK_PORT='0')
   process=subprocess.Popen([str(ROOT/'target/debug/agent-desk')],env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
   try:
    ready=queue.Queue();threading.Thread(target=lambda:ready.put(process.stdout.readline()),daemon=True).start()
    address,token=ready.get(timeout=15).strip().split('=',1)[1].split('/#token=')
    def api(path,method='GET',data=None):
     req=urllib.request.Request(address+'/api/'+path,method=method,data=None if data is None else json.dumps(data).encode(),headers={'Authorization':'Bearer '+token,'Content-Type':'application/json'})
     with urllib.request.urlopen(req,timeout=15) as response:return json.load(response)
    self.assertTrue(api('agy/status')['installed'])
    self.assertEqual(api('models?engine=agy')['models'][-1]['effort_levels'],['high'])
    project=api('projects','POST',{'path':directory});created=api('tasks','POST',{'project_id':project['id'],'title':'ACP test'});sid=created['session']['id']
    api(f'sessions/{sid}/send','POST',{'prompt':'Inspect','engine':'agy','model':'gemini-test','effort':'high'})
    deadline=time.monotonic()+15;answered=False
    while True:
     events=api(f'sessions/{sid}/events')
     if any(e['kind']=='error' for e in events):self.fail(str(events))
     permission=next((e for e in events if e['kind']=='permission'),None)
     if permission and not answered:
      api(f'sessions/{sid}/approval','POST',{'request_id':permission['payload']['request_id'],'allow':False});answered=True
     if any(e['kind']=='done' for e in events):break
     self.assertLess(time.monotonic(),deadline);threading.Event().wait(.05)
    self.assertTrue(answered)
    self.assertTrue(any(e['kind']=='text' and e['payload']['text']=='Xin chào ACP' for e in events))
    self.assertEqual(api('state')['sessions'][0]['model'],'gemini-test')
   finally:
    process.terminate();process.wait(timeout=15);process.stdout.close();process.stderr.close()

if __name__=='__main__':unittest.main()
