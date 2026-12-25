"""启动本机隔离宿主、数据库与受控上游，退出时停止并清理自建资源。"""
from pathlib import Path
import http.server,threading,json,secrets,subprocess,os,time,urllib.request,signal,uuid,re,sys,argparse,tempfile,shutil,socket
ROOT=Path(__file__).resolve().parents[1]
MARKDOWN_FIXTURE = r'''**最少取出 \(21\) 颗。 ** 这里利用了题目给出的条件，可以凭手感辨别形状

### 推导过程

- 五角星糖果先取 12 颗
- 圆形糖果再取 9 颗

| 形状 | 数量 |
| --- | --- |
| 五角星 | 12 |
| 圆形 | 9 |

\[12+9=21\]

```text
**代码保留原样 ** \(literal\)
```

这是本机受控验收回答，不是真实模型结果
'''
parser=argparse.ArgumentParser(description='启动完全隔离的 CPR 插件业务验证环境，仅调用受控上游')
parser.add_argument('--cpr-dir',type=Path,required=True)
parser.add_argument('--postgres-bin',type=Path,required=True)
parser.add_argument('--redis-server',type=Path,required=True)
parser.add_argument('--library-dir',type=Path)
parser.add_argument('--upgrade-cpr-dir',type=Path)
parser.add_argument('--matrix-cpr-dir',type=Path,action='append',default=[])
parser.add_argument('--pool-quota-fixture', action='store_true')
parser.add_argument('--cache-fixture', action='store_true')
parser.add_argument('--astra-fixture', action='store_true')
parser.add_argument('--catalog-padding', type=int, default=0, metavar='BYTES')
args=parser.parse_args()
if not 0 <= args.catalog_padding <= 1000000 or (args.catalog_padding and not args.astra_fixture):
    parser.error('--catalog-padding requires --astra-fixture and 0–1000000 bytes')
WORK=ROOT/'.runtime/integration';WORK.mkdir(parents=True,exist_ok=True)
CPR=args.cpr_dir.resolve()
RUNTIME=Path(tempfile.mkdtemp(prefix='cpr-eval-'));RUNTIME.chmod(0o755)
if (WORK/'stop').exists():(WORK/'stop').unlink()
for name in ['upgrade-host','host-upgraded','switch-host','switch-complete','host-observation.json']:(WORK/name).unlink(missing_ok=True)
signal.signal(signal.SIGTERM,lambda *_:sys.exit(0))
password='Eval9!'+secrets.token_hex(16)
pgbin=args.postgres_bin.resolve()
env=os.environ.copy()
if args.library_dir:env['LD_LIBRARY_PATH']=str(args.library_dir.resolve())
children=[]
control_written=False
def spawn(args,log,cwd=RUNTIME,as_nobody=False):
    if as_nobody and os.geteuid()==0:args=['runuser','-u','nobody','--',*map(str,args)]
    handle=open(RUNTIME/log,'ab')
    p=subprocess.Popen(list(map(str,args)),cwd=cwd,env=env,stdout=handle,stderr=subprocess.STDOUT,start_new_session=True)
    children.append(p);return p
def run(args,as_nobody=False):
    if as_nobody and os.geteuid()==0:args=['runuser','-u','nobody','--',*map(str,args)]
    p=subprocess.run(list(map(str,args)),cwd=RUNTIME,env=env,capture_output=True)
    if p.returncode:raise RuntimeError(p.stderr.decode(errors='replace')[-1500:])
    return p.stdout
def wait_url(url):
    for _ in range(480):
        if 'app' in globals() and app.poll() is not None:raise RuntimeError('CPR host exited during startup')
        try:
            if urllib.request.build_opener(urllib.request.ProxyHandler({})).open(url,timeout=1).status<300:return
        except Exception:time.sleep(.25)
    raise RuntimeError('Server did not become ready')


def decode_fixture_body(body, encoding):
    if encoding != 'zstd':
        return json.loads(body)
    # The OAuth transport compresses request bodies. Keep the fixture output bounded.
    import ctypes
    library=ctypes.CDLL('libzstd.so.1')
    library.ZSTD_decompress.argtypes=[ctypes.c_void_p,ctypes.c_size_t,ctypes.c_char_p,ctypes.c_size_t]
    library.ZSTD_decompress.restype=ctypes.c_size_t
    library.ZSTD_isError.argtypes=[ctypes.c_size_t]
    library.ZSTD_isError.restype=ctypes.c_uint
    output=ctypes.create_string_buffer(1024*1024)
    length=library.ZSTD_decompress(output,len(output),body,len(body))
    if library.ZSTD_isError(length):
        raise ValueError('Fixture cannot decode bounded zstd body')
    return json.loads(output.raw[:length])


class Mock(http.server.BaseHTTPRequestHandler):
    calls=[];lock=threading.Lock();closed=0;active=0;peak=0;per_account={};account_peak={}
    quota_reads=[]
    def pool_quota(self, alias):
        if not args.pool_quota_fixture or not self.headers.get('Authorization', '').endswith('-fixture-pool-'+alias.lower()):
            return None
        return json.loads((WORK/'pool-fixture.json').read_text()).get(alias)
    def do_POST(self):
        alias=self.headers.get("Authorization", "").rsplit("-",1)[-1].upper()
        if alias not in list("ABCDEFGH"):raise ValueError("Only controlled fixture credentials are accepted")
        with self.lock:
            type(self).active+=1;type(self).peak=max(self.peak,self.active);self.per_account[alias]=self.per_account.get(alias,0)+1;self.account_peak[alias]=max(self.account_peak.get(alias,0),self.per_account[alias])
        self.observation={"account":alias,"start":time.monotonic(),"model":""}
        try:self.respond()
        finally:
            with self.lock:
                self.observation["end"]=time.monotonic();type(self).active-=1;self.per_account[alias]-=1
    def log_message(self,*args):pass
    def do_GET(self):
        if args.pool_quota_fixture and self.path.split('?')[0] == '/backend-api/wham/usage':
            alias=self.headers.get('Authorization','').rsplit('-',1)[-1].upper()
            quota=self.pool_quota(alias)
            if quota is None:
                self.send_error(404)
                return
            with self.lock:self.quota_reads.append(alias)
            if quota.get('fail'):
                self.send_error(503)
                return
            reached=max(quota['weekly'],quota['short']) >= 100
            document={
                'plan_type':quota['plan'], 'rate_limit':{'allowed':not reached, 'limit_reached':reached,
                    'primary_window':{'used_percent':quota['short'],'limit_window_seconds':18000,'reset_at':quota['shortReset']},
                    'secondary_window':{'used_percent':quota['weekly'],'limit_window_seconds':604800,'reset_at':quota['weeklyReset']}}
            }
        elif args.pool_quota_fixture and self.path.split('?')[0] == '/backend-api/codex/models':
            document={'models':[{'slug':'eval-pool','display_name':'Pool fixture'}]}
        else:
            document={'object':'list','data':[{'id':n,'object':'model','owned_by':'fixture'}for n in ['eval-candy','eval-ciallo','eval-ciallo-incomplete','eval-markdown','eval-fp','eval-pelican','eval-pelican-slow','eval-pelican-resume','eval-pelican-wrapped','eval-error','eval-incomplete','eval-slow','eval-large','eval-batch','eval-partial','gpt-6.3-astra','gpt-6.2-sol','gpt-6.2-astra']]}
        if args.astra_fixture and 'data' in document:
            document['data'].append({'id':'gpt-6.3-astra','object':'model','owned_by':'fixture'})
        if args.astra_fixture and args.catalog_padding and self.path.startswith('/v1/models'):
            profile = {
                'visibility': 'list', 'supported_in_api': True, 'shell_type': 'shell_command',
                'base_instructions': 'A' * args.catalog_padding, 'description': 'Local fixture',
                'default_reasoning_level': 'low', 'supported_reasoning_levels': [
                    {'effort': 'low', 'description': 'Local fixture'}],
                'additional_speed_tiers': [], 'service_tiers': [], 'supports_parallel_tool_calls': True,
                'supports_reasoning_summary_parameter': False, 'default_reasoning_summary': 'none',
                'support_verbosity': False, 'truncation_policy': {'mode': 'tokens', 'limit': 10000},
                'context_window': 100000, 'max_context_window': 100000, 'effective_context_window_percent': 95,
                'input_modalities': ['text'], 'experimental_supported_tools': [], 'supports_search_tool': False,
                'supports_image_detail_original': False, 'web_search_tool_type': 'text',
                'include_skills_usage_instructions': False, 'use_responses_lite': False,
            }
            ids = ['gpt-6.3-astra', 'gpt-6.2-sol', 'gpt-6.1-sol', 'gpt-6.2-astra']
            document = {'models': [dict(profile, slug=m, display_name=m, priority=j) for j, m in enumerate(ids)]}
        data=json.dumps(document).encode()
        self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',len(data));self.end_headers();self.wfile.write(data)
    def respond(self):
        body=decode_fixture_body(self.rfile.read(int(self.headers.get('Content-Length',0))), self.headers.get('Content-Encoding'))
        model=body.get('model','')
        with self.lock:
            self.observation.update({'model':model,'body':body,'effort':(body.get('reasoning') or {}).get('effort')});self.calls.append(self.observation);index=len(self.calls)
            same_model_count=sum(c['model']==model for c in self.calls)
        if args.astra_fixture and self.observation['account'] == 'B' and (WORK/'astra-error').exists():
            scenario = (WORK/'astra-error').read_text()
            status, code = {
                '429': (429, 'rate_limit_exceeded'),
                'quota': (429, 'usage_limit_reached'),
                '503': (503, 'server_error'),
            }[scenario]
            data = json.dumps({'error': {'message': 'local fixture', 'type': code, 'code': code}}).encode()
            self.send_response(status)
            self.send_header('Content-Type', 'application/json')
            self.send_header('Content-Length', len(data))
            self.send_header('Retry-After', '30' if status == 429 else '0')
            self.end_headers()
            self.wfile.write(data)
            return
        if args.astra_fixture and self.observation['account']=='B' and (WORK/'astra-reject').exists():
            data=json.dumps({'error':{'message':'fixture group exhausted','type':'billing_error'}}).encode()
            self.send_response(403);self.send_header('Content-Type','application/json');self.send_header('Content-Length',len(data));self.end_headers();self.wfile.write(data);return
        if model=='eval-error':
            data=json.dumps({'error':{'message':'Isolated fixture failure','type':'invalid_request_error','code':'fixture_error'}}).encode()
            self.send_response(400);self.send_header('Content-Type','application/json');self.send_header('Content-Length',len(data));self.end_headers();self.wfile.write(data);return
        text=MARKDOWN_FIXTURE if model=='eval-markdown' else '21'
        if model in ['eval-ciallo', 'eval-ciallo-incomplete']:
            messages=body.get('input')
            plain=messages in ([{'role':'user','content':'ciallo'}], [{'role':'user','content':[{'type':'input_text','text':'ciallo'}]}])
            self.observation['plainCiallo']=plain and not body.get('instructions') and not body.get('tools')
            text='Partial Ciallo fixture.' if model=='eval-ciallo-incomplete' else 'Hello from the Ciallo fixture.'
        if model in ['eval-pelican','eval-pelican-slow','eval-pelican-resume']:text='```html\n<svg xmlns="http://www.w3.org/2000/svg" width="360" height="200"><rect width="360" height="200" fill="#eef5ff"/><circle cx="90" cy="150" r="30" fill="none" stroke="#246"/><circle cx="240" cy="150" r="30" fill="none" stroke="#246"/><text x="90" y="70">Pelican test fixture</text></svg>\n```'
        if model == 'eval-pelican-wrapped':
            text = ('Here is the drawing.\n```html\n<html><body><svg viewBox="0 0 240 120">'
                    '<defs><circle id="wheel" r="30" fill="none" stroke="#246"/></defs>'
                    '<use href="#wheel" x="45" y="80"/><use href="#wheel" x="195" y="80"/>'
                    '<text x="65" y="40">Pelican test fixture</text>'
                    '</svg></body></html>\n```\nRendered as an illustration.')
        if model in ['eval-fp','eval-partial']:
            fixtures=json.loads((ROOT/'backend/tests/fixtures/fingerprint.json').read_text())
            content=json.dumps(body,ensure_ascii=False)
            suite=json.loads((ROOT/'data/enrollment-suite.json').read_text())
            count=next((c['expected_count']for c in suite if c['prompt'] in content.replace('\\n','\n')),240)
            numbers=re.findall(r'\d+',fixtures[(index-1)%3]['text'])
            text=json.dumps((numbers*4)[:count])
            if model=='eval-partial' and same_model_count==3:text='invalid controlled sample'
        rid='resp_fixture_'+str(index);mid='msg_fixture_'+str(index)
        item={'id':mid,'type':'message','role':'assistant','status':'completed','content':[{'type':'output_text','text':text,'annotations':[]}]}
        response={'id':rid,'object':'response','status':'completed','model':model,'output':[item],'usage':{'input_tokens':20,'output_tokens':5,'total_tokens':25,'input_tokens_details':{'cached_tokens':0},'output_tokens_details':{'reasoning_tokens':0}}}
        if args.cache_fixture and model == 'eval-pool':
            # The first request for each alias is made through the source Key.
            alias = self.observation['account']
            if alias in ('F', 'G'):
                total, cached = (100000, 95000) if alias == 'F' else (300000, 120000)
                response['usage'].update(input_tokens=total, total_tokens=total+5,
                                         input_tokens_details={'cached_tokens': cached})
            else:
                response['usage'].pop('input_tokens_details')
        events=[('response.created',{'response':dict(response,status='in_progress',output=[])}),('response.output_item.added',{'output_index':0,'item':dict(item,status='in_progress',content=[])}),('response.content_part.added',{'item_id':mid,'output_index':0,'content_index':0,'part':{'type':'output_text','text':'','annotations':[]}}),('response.output_text.delta',{'item_id':mid,'output_index':0,'content_index':0,'delta':text}),('response.output_text.done',{'item_id':mid,'output_index':0,'content_index':0,'text':text}),('response.output_item.done',{'output_index':0,'item':item})]
        if quota:=self.pool_quota(self.observation['account']):
            events.insert(1, ('codex.rate_limits', {'plan_type':quota['plan'],'rate_limits':{'allowed':True,'limit_reached':False,
                'primary':{'used_percent':quota['short'],'window_minutes':300,'reset_at':quota['shortReset']},
                'secondary':{'used_percent':quota['weekly'],'window_minutes':10080,'reset_at':quota['weeklyReset']}}}))
        if model not in ['eval-incomplete','eval-ciallo-incomplete'] and not(model=='eval-pelican-resume' and same_model_count==1):events.append(('response.completed',{'response':response}))
        truncate=False
        if args.astra_fixture and self.observation['account']=='C' and (WORK/'astra-cut').exists():
            truncate=(WORK/'astra-cut').read_text()=='truncate'
            events=events[:4]  # End after a delivered delta without a terminal event.
        if model=='eval-large':
            large=[('response.output_text.delta',{'item_id':mid,'output_index':0,'content_index':0,'delta':'','fixture_padding':'r'*8192}) for _ in range(800)]
            events=events[:3]+large+events[3:]
        data=''.join('event: '+kind+'\ndata: '+json.dumps(dict(type=kind,**payload))+'\n\n'for kind,payload in events).encode()
        self.send_response(200);self.send_header('Content-Type','text/event-stream');self.send_header('Content-Length',len(data)+(100 if truncate else 0));self.end_headers()
        if truncate:
            self.wfile.write(data);self.wfile.flush()
            time.sleep(.4)
            self.close_connection=True
            return
        try:
            if model=='eval-pelican-slow' or (model=='eval-pelican-resume' and same_model_count>1):
                first=data.index(b'\n\n')+2
                self.wfile.write(data[:first]);self.wfile.flush()
                time.sleep(165)
                self.wfile.write(data[first:]);return
            if model=='eval-slow':time.sleep(10)
            if model=='eval-batch':time.sleep(8 if self.observation['account']=='A' else 2)
            self.wfile.write(data)
        except (BrokenPipeError,ConnectionResetError):
            with self.lock:self.closed+=1
try:
    db=RUNTIME/'pg';db.mkdir();db.chmod(0o700)
    if os.geteuid()==0:os.chown(db,65534,65534)
    pw=RUNTIME/'pg.pass';pw.write_text(password);pw.chmod(0o600)
    if os.geteuid()==0:os.chown(pw,65534,65534)
    run([pgbin/'initdb','-D',db,'--username=cpr_eval','--pwfile='+str(pw),'--auth-host=scram-sha-256','--auth-local=trust','--no-locale','--encoding=UTF8'],True)
    spawn([pgbin/'postgres','-D',db,'-p','15432','-h','127.0.0.1','-k',db,'-c','shared_buffers=16MB','-c','max_connections=30'],'postgres.log',as_nobody=True)
    for _ in range(50):
        if subprocess.run([str(pgbin/'pg_isready'),'-h','127.0.0.1','-p','15432'],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL).returncode==0:break
        time.sleep(.2)
    env['PGPASSWORD']=password
    run([pgbin/'createdb','-h','127.0.0.1','-p','15432','-U','cpr_eval','cpr_eval'])
    redis=spawn([args.redis_server.absolute(),'--bind','127.0.0.1','--port','16379','--requirepass',password,'--save','','--appendonly','no'],'redis.log')
    for _ in range(50):
        if redis.poll() is not None:raise RuntimeError((RUNTIME/'redis.log').read_text(errors='replace').replace(password,'[REDACTED]')[-1000:])
        try:
            with socket.create_connection(('127.0.0.1',16379),timeout=.5) as connection:
                connection.sendall(f'AUTH {password}\r\n'.encode())
                if connection.recv(64).startswith(b'+OK'):break
        except OSError:pass
        time.sleep(.1)
    else:raise RuntimeError('Test Redis did not become ready')
    deploy=RUNTIME/'deploy';deploy.mkdir()
    template=json.loads((ROOT/'integration/config-template.json').read_text())
    template['host']['listen']={'host':'127.0.0.1','port':18380}
    template['host']['runtime_data_dir']=str(RUNTIME/'data')
    template['host']['logging']['file']['enabled']=False
    template['store']['database']={'url':'postgres://cpr_eval@127.0.0.1:15432/cpr_eval','password':password}
    template['store']['redis']={'url':'redis://127.0.0.1:16379/','password':password}
    template['admin']['default_username']='eval-admin';template['admin']['default_password']=password
    template['api']['asset_directory']=str(CPR/'web/dist')
    if args.pool_quota_fixture:
        template['openai'].update({
            'api':{'base_url':'http://127.0.0.1:18381/backend-api'},
            'auth':{'refresh_enabled':False,'oauth_client_id':'fixture-codex','oauth_token_endpoint':'http://127.0.0.1:18381/fixture-token'},
            'ws_pool':{'enabled':False},
        })
    (deploy/'config.yaml').write_text(json.dumps(template));(deploy/'config.yaml').chmod(0o600)
    upstream=http.server.ThreadingHTTPServer(('127.0.0.1',18381),Mock);upstream.daemon_threads=True
    threading.Thread(target=upstream.serve_forever,daemon=True).start()
    app=spawn([CPR/'codex-proxy-rs'],'app.log')
    try:wait_url('http://127.0.0.1:18380/healthz')
    except Exception:
        print((RUNTIME/'app.log').read_text(errors='replace').replace(password, '[REDACTED]')[-4500:]);raise
    control={'root':str(RUNTIME),'username':'eval-admin','password':password,'base':'http://127.0.0.1:18380'}
    if args.pool_quota_fixture:control['pool_quota_fixture']=True
    if args.cache_fixture:control['cache_fixture']=True
    if args.astra_fixture:control.update(astra_fixture=True, catalog_padding=args.catalog_padding, fixture_pid=app.pid)
    (WORK/'control.json').write_text(json.dumps(control));(WORK/'control.json').chmod(0o600)
    control_written=True
    print('Isolated CPR host ready on 127.0.0.1:18380',flush=True)
    for _ in range(3600):
        if (WORK/'stop').exists():break
        if (WORK/'switch-host').exists():
            target=int((WORK/'switch-host').read_text())
            if target<0 or target>=len(args.matrix_cpr_dir):raise RuntimeError('Unregistered matrix host')
            upgraded=args.matrix_cpr_dir[target].resolve()
            (WORK/'switch-host').unlink()
            os.killpg(app.pid,signal.SIGTERM);app.wait(timeout=15)
            template['api']['asset_directory']=str(upgraded/'web/dist')
            (deploy/'config.yaml').write_text(json.dumps(template))
            app=spawn([upgraded/'codex-proxy-rs'],'app.log');wait_url('http://127.0.0.1:18380/healthz')
            (WORK/'switch-complete').write_text(str(target))
            print('Isolated matrix host switched, database preserved',flush=True)
        if args.upgrade_cpr_dir and (WORK/'upgrade-host').exists():
            (WORK/'upgrade-host').unlink()
            os.killpg(app.pid,signal.SIGTERM);app.wait(timeout=15)
            upgraded=args.upgrade_cpr_dir.resolve()
            template['api']['asset_directory']=str(upgraded/'web/dist')
            (deploy/'config.yaml').write_text(json.dumps(template))
            app=spawn([upgraded/'codex-proxy-rs'],'app.log')
            wait_url('http://127.0.0.1:18380/healthz')
            (WORK/'host-upgraded').write_text('ready')
            print('Isolated CPR host upgraded with database preserved',flush=True)

        if app.poll() is not None:raise RuntimeError('CPR host exited')
        temporary=WORK/'upstream-observations.tmp'
        temporary.write_text(json.dumps({'models':[c['model']for c in Mock.calls],'closed':Mock.closed,'peak':Mock.peak,'active':Mock.active,'account_peak':Mock.account_peak,'quota_reads':Mock.quota_reads,'timeline':[{k:v for k,v in c.items() if k!='body'}for c in Mock.calls],'request_facts':[{'model':c['model'],'instructions_chars':len(c['body'].get('instructions','')),'input_items':len(c['body'].get('input',[])),'tools':len(c['body'].get('tools',[])),'tool_choice':c['body'].get('tool_choice')}for c in Mock.calls]}))
        temporary.replace(WORK/'upstream-observations.json')
        time.sleep(1)
finally:
    for child in reversed(children):
        if child.poll() is None:
            os.killpg(child.pid,signal.SIGTERM)
            try:child.wait(timeout=10)
            except subprocess.TimeoutExpired:os.killpg(child.pid,signal.SIGKILL)
    if control_written:(WORK/'control.json').unlink(missing_ok=True)
    shutil.rmtree(RUNTIME)
    print('Isolated host stopped; temporary database and credentials removed',flush=True)
