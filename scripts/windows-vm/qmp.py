"""qmp.py shot FILE | key a-b ... | click X Y [double|right] (pixels of WxH, default 1920x1080)
| drag X1 Y1 X2 Y2 | text TEXT. SIZE=WxH changes the size of the screen."""
import json,socket,sys,time,os
s=socket.socket(socket.AF_UNIX); s.connect(os.path.join(os.environ['KARTARO_VM'],'qmp.sock')); f=s.makefile('rw')
f.readline()
def q(c,**a):
    f.write(json.dumps({'execute':c,'arguments':a})+'\n'); f.flush()
    while True:
        r=json.loads(f.readline())
        if 'return' in r or 'error' in r:
            if 'error' in r: print(r['error'],file=sys.stderr)
            return r
q('qmp_capabilities')
def key(combo): q('send-key',keys=[{'type':'qcode','data':k} for k in combo.split('+')])
c=sys.argv[1]; a=sys.argv[2:]
if c=='shot': q('screendump',filename=os.path.abspath(a[0]),format='png')
elif c=='key':
    for k in a: key(k); time.sleep(.15)
elif c=='click':
    w,h=map(int,os.environ.get('SIZE','1920x1080').split('x')); b='right' if 'right' in a else 'left'
    q('input-send-event',events=[{'type':'abs','data':{'axis':x,'value':int(int(v)*32767/m)}} for x,v,m in(('x',a[0],w),('y',a[1],h))]); time.sleep(.1)
    for _ in range(2 if 'double' in a else 1):
        for d in(True,False): q('input-send-event',events=[{'type':'btn','data':{'button':b,'down':d}}]); time.sleep(.05)
elif c=='drag':
    def mv(x,y): q('input-send-event',events=[{'type':'abs','data':{'axis':n,'value':int(v*32767/m)}} for n,v,m in zip('xy',(x,y),map(int,os.environ.get('SIZE','1920x1080').split('x')))])
    x1,y1,x2,y2=map(int,a[:4]); mv(x1,y1); time.sleep(.2)
    q('input-send-event',events=[{'type':'btn','data':{'button':'left','down':True}}]); time.sleep(.2)
    for i in range(1,21): mv(x1+(x2-x1)*i//20,y1+(y2-y1)*i//20); time.sleep(.03)
    time.sleep(.3); q('input-send-event',events=[{'type':'btn','data':{'button':'left','down':False}}])
elif c=='text':
    M={' ':'spc','-':'minus','.':'dot','/':'slash','\\':'backslash',',':'comma',';':'semicolon',"'":'apostrophe','=':'equal','\n':'ret'}
    S={'_':'minus',':':'semicolon','"':'apostrophe','!':'1','#':'3','$':'4','&':'7','|':'backslash','>':'dot','?':'slash'}
    for ch in a[0]:
        key('shift+'+S[ch] if ch in S else 'shift+'+ch.lower() if ch.isupper() else M.get(ch,ch)); time.sleep(.04)
