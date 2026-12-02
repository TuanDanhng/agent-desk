"""Exercise the installed-CLI adapter over HTTP using a deterministic fake CLI."""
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

ROOT = Path(__file__).resolve().parents[1]
BINARY = Path(os.environ.get("AGENT_DESK_TEST_BINARY", ROOT / "target/debug/agent-desk"))

FAKE = r'''#!/usr/bin/python3
import json,sys,os
if '--version' in sys.argv:
 print('2.1.334 (Claude Code)');sys.exit(0)
if sys.argv[1:3]==['auth','status']:
 print(json.dumps({'loggedIn':True,'authMethod':'test'}));sys.exit(0)
assert '-p' in sys.argv or '--print' in sys.argv
assert '--bare' not in sys.argv
assert '--dangerously-skip-permissions' not in sys.argv
assert '--permission-prompts' in sys.argv and sys.argv[sys.argv.index('--permission-prompts')+1]=='none'
assert '--permission-mode' in sys.argv and sys.argv[sys.argv.index('--permission-mode')+1]=='manual'
prompt=sys.stdin.read()
assert prompt.strip()
assert prompt not in sys.argv
with open(os.environ['CLI_TEST_CALLS'],'a') as f:f.write(json.dumps({'args':sys.argv,'prompt':prompt})+'\n')
sid='11111111-1111-4111-8111-111111111111'
for event in [
 {'type':'system','subtype':'init','session_id':sid},
 {'type':'stream_event','event':{'type':'content_block_delta','delta':{'type':'text_delta','text':'Xin chào từ CLI 🧪'}}},
 {'type':'assistant','message':{'content':[{'type':'text','text':'Xin chào từ CLI 🧪'}]}},
 {'type':'result','subtype':'success','is_error':False,'session_id':sid,'result':'Xin chào từ CLI 🧪'}
]:print(json.dumps(event),flush=True)
'''

class LocalCliTest(unittest.TestCase):
    def test_local_login_stream_and_resume_without_app_key(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            cli = root / 'claude'
            cli.write_text(FAKE)
            cli.chmod(0o700)
            calls = root / 'calls.jsonl'
            env = {k:v for k,v in os.environ.items() if k not in ('ANTHROPIC_API_KEY','ANTHROPIC_API_KEY_FILE')}
            env.update(AGENT_DESK_CLAUDE_BIN=str(cli), AGENT_DESK_CREDENTIAL_STORE='environment',
                       AGENT_DESK_DATA=str(root/'data'), AGENT_DESK_PORT='0', CLI_TEST_CALLS=str(calls))
            process = subprocess.Popen([str(BINARY)], env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
            try:
                ready = queue.Queue()
                threading.Thread(target=lambda: ready.put(process.stdout.readline()), daemon=True).start()
                url = ready.get(timeout=15).strip().split('=',1)[1]
                address, token = url.split('/#token=')
                def api(path,method='GET',data=None):
                    req=urllib.request.Request(address+'/api/'+path, method=method,
                        data=None if data is None else json.dumps(data).encode(),
                        headers={'Authorization':'Bearer '+token,'Content-Type':'application/json'})
                    with urllib.request.urlopen(req,timeout=15) as response:return json.load(response)
                status=api('cli/status')
                self.assertTrue(status['installed'])
                self.assertTrue(status['authenticated'])
                self.assertFalse(api('health')['engine_available'])
                project=api('projects','POST',{'path':directory})
                created=api('tasks','POST',{'project_id':project['id'],'title':'CLI without API setup'})
                sid=created['session']['id']
                for index in range(2):
                    api(f'sessions/{sid}/send','POST',{'prompt':f'Kiểm tra lần {index}', 'engine':'cli', **({'model':'sonnet'} if index else {})})
                    deadline=time.monotonic()+15
                    while True:
                        events=api(f'sessions/{sid}/events')
                        if sum(e['kind']=='done' for e in events)==index+1:break
                        if any(e['kind']=='error' for e in events):self.fail(str(events))
                        self.assertLess(time.monotonic(),deadline)
                        threading.Event().wait(.05)
                    # Completion persistence precedes run registry cleanup by a few instructions.
                    threading.Event().wait(.1)
                self.assertEqual(sum(e['kind']=='text' for e in events),2)
                records=[json.loads(line) for line in calls.read_text().splitlines()]
                self.assertEqual(len(records),2)
                self.assertNotIn('--resume',records[0]['args'])
                self.assertNotIn('--model',records[0]['args'])
                self.assertIn('--model',records[1]['args'])
                self.assertEqual(records[1]['args'][records[1]['args'].index('--model')+1],'sonnet')
                self.assertEqual(api('state')['sessions'][0]['model'],'sonnet')
                self.assertEqual(api('state')['sessions'][0]['engine_mode'],'cli')
                self.assertIn('--resume',records[1]['args'])
                self.assertIn('11111111-1111-4111-8111-111111111111',records[1]['args'])
                self.assertFalse((root/'data/api-key').exists())
            finally:
                process.terminate()
                process.wait(timeout=15)
                process.stdout.close()
                process.stderr.close()

if __name__=='__main__':unittest.main()
