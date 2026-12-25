"""Copies the built tests to the VM and runs them. Prints only the failures. Args: names of the tests to run (default: all)."""
import re,subprocess,sys,os,tarfile,concurrent.futures as cf
T=os.environ['KARTARO_VM']; K=['-i',T+'/key','-o','BatchMode=yes','-o','UserKnownHostsFile='+T+'/known_hosts','-o','LogLevel=ERROR']
LIMIT=int(os.environ.get('LIMIT','100'))
exes=dict((os.path.basename(p).rsplit('-',1)[0],p) for p in re.findall(r'Executable .*\((.*?\.exe)\)',open(T+'/build.log').read()))
want=sys.argv[1:] or list(exes)
def ssh(c,**k): return subprocess.run(['ssh',*K,'-p','2222','tester@127.0.0.1',c],capture_output=True,text=True,errors='replace',**k)
main=T+'/target/x86_64-pc-windows-msvc/debug/kartaro.exe'
with tarfile.open(T+'/ship.tar','w') as t:
    for n in want: t.add(exes[n],arcname='t/'+n+'.exe')
    # The tests of the CLI have the path of this computer in them.
    t.add(main,arcname=main.lstrip('/'))
ssh('taskkill /F /IM kartaro.exe')
subprocess.run(['scp','-q',*K,'-P','2222',T+'/ship.tar','tester@127.0.0.1:C:/ship.tar'],check=True)
win=lambda p: 'C:'+p.replace('/','\\')
top='/'+main.split('/')[1]
ssh('mkdir '+win(os.getcwd()+'/crates/cli')+' & mkdir C:\\t & mkdir '+win(os.path.dirname(main)))
# Git Bash reads the path `/home/...` in its own folder.
ssh(f'if not exist "C:\\Program Files\\Git{win(top)[2:]}" mklink /J "C:\\Program Files\\Git{win(top)[2:]}" {win(top)}')
r=ssh(r'cd /d C:\ && tar -xf ship.tar'); print(r.stderr,end='')
def run(n):
    # Each test program has its own time limit, so one that hangs does not hide the others.
    ps=(f"$p=Start-Process C:\\t\\{n}.exe -ArgumentList '{os.environ.get('ARGS','')} --color=never' -WorkingDirectory C:\\t -PassThru -NoNewWindow -RedirectStandardOutput C:\\t\\{n}.out -RedirectStandardError C:\\t\\{n}.err; $h=$p.Handle;"
        f"if(-not $p.WaitForExit({LIMIT*1000})){{'HANG'; taskkill /F /T /PID $p.Id | Out-Null}} else {{\"EXIT $($p.ExitCode)\"}}; Get-Content -Raw -Encoding UTF8 C:\\t\\{n}.out; Get-Content -Raw -Encoding UTF8 C:\\t\\{n}.err")
    import base64
    return n,ssh('powershell -NoProfile -EncodedCommand '+base64.b64encode(ps.encode('utf-16le')).decode()).stdout
os.makedirs(T+'/out',exist_ok=True)
failed=False
with cf.ThreadPoolExecutor(int(os.environ.get("JOBS","1"))) as ex:
    for n,o in ex.map(run,want):
        open(f'{T}/out/{n}.txt','w').write(o)
        res=re.findall(r'^test result:.*',o,re.M); print(f'== {n}: {o.split(chr(10))[0].strip()} {res[-1] if res else ""}')
        failed|=o.split('\n')[0].strip()!='EXIT 0'
        started=re.findall(r'^test (\S+) \.\.\. (\w+)?',o,re.M)
        for t,s in started:
            if s!='ok' and s!='ignored': print('   FAILED',t)
sys.exit(failed)
