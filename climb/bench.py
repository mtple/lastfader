"""Measures how much of a known problem Last Fader repairs. See README.md.

  bench.py make <songs folder> <tests folder>               spoil finished songs in known ways
  bench.py run <lastfader> <tests folder> <out.json> [kinds] [--hidden]
  bench.py compare <old.json> <new.json>
"""
import concurrent.futures as cf, glob, hashlib, json, os, re, shutil, subprocess, sys, tempfile
os.environ.setdefault("OMP_NUM_THREADS","1"); os.environ.setdefault("OPENBLAS_NUM_THREADS","1")
import numpy as np, soundfile as sf
from scipy.signal import butter, sosfilt
import score
from readings import SR, kw, lfilter, match, rd
def biq(kind,f,g,q=.7):
    A=10**(g/40); w=2*np.pi*f/SR; c=np.cos(w); al=np.sin(w)/2/q; s=2*np.sqrt(A)*al
    if kind=='bell': b=[1+al*A,-2*c,1-al*A]; a=[1+al/A,-2*c,1-al/A]
    if kind=='low':  b=[A*((A+1)-(A-1)*c+s),2*A*((A-1)-(A+1)*c),A*((A+1)-(A-1)*c-s)]; a=[(A+1)+(A-1)*c+s,-2*((A-1)+(A+1)*c),(A+1)+(A-1)*c-s]
    if kind=='high': b=[A*((A+1)+(A-1)*c+s),-2*A*((A-1)+(A+1)*c),A*((A+1)+(A-1)*c-s)]; a=[(A+1)-(A-1)*c+s,2*((A-1)-(A+1)*c),(A+1)-(A-1)*c-s]
    return np.array([[*(np.array(b)/a[0]),*(np.array(a)/a[0])]])
def eq(x,*bands):
    for b in bands: x=sosfilt(biq(*b),x,axis=0)
    return x
def side(x,db):
    m=x.mean(1); s=(x[:,0]-x[:,1])/2*10**(db/20); return np.stack([m+s,m-s],1)
def unlimit(x,db):
    # gives hits back the height a limiter takes away: fast level over slow level, expanded
    e=np.abs(x).max(1); f=lfilter([1-np.exp(-1/(.001*SR))],[1,-np.exp(-1/(.001*SR))],e); s=lfilter([1-np.exp(-1/(.12*SR))],[1,-np.exp(-1/(.12*SR))],e)
    r=20*np.log10((f+1e-6)/(s+1e-6)); g=np.clip(r-2,0,8)/8*db; return x*10**(g/20)[:,None]
def swing(x,db):
    # loud moments louder and quiet ones quieter, over a tenth of a second or so
    e=(kw(x)**2).sum(1); s=np.sqrt(lfilter([1-np.exp(-1/(.08*SR))],[1,-np.exp(-1/(.08*SR))],e)); l=20*np.log10(s+1e-6); l-=np.median(l); return x*10**(np.clip(l*db,-8,6)/20)[:,None]
def spikes(x,db):
    # harsh only when it's loud: 2.5 to 6 kHz lifted on its own loudest moments
    sos=butter(2,[2500,6000],'band',fs=SR,output='sos'); h=sosfilt(sos,x,axis=0); e=np.sqrt(lfilter([1-np.exp(-1/(.01*SR))],[1,-np.exp(-1/(.01*SR))],(h**2).sum(1))); t=np.percentile(e,75)+1e-9
    g=np.clip(20*np.log10((e+1e-9)/t),0,6)/6; return x+h*((10**(g*db/20)-1)[:,None])
# name: (what it does for a strength from 0 to 1, what a musician might say)
# name: (what it does: q picks where, a is how many dB), what a musician might say.
D={
 'dull':   (lambda x,q,a:eq(x,('high',4000+4000*q,-a)),["it sounds dull","the top is lifeless"]),
 'bright': (lambda x,q,a:eq(x,('high',4000+4000*q,a)),["it's too bright","too much treble"]),
 'muddy':  (lambda x,q,a:eq(x,('bell',200+200*q,a,.8)),["it's muddy","it sounds cloudy"]),
 'thin':   (lambda x,q,a:eq(x,('low',150+120*q,-a)),["it sounds thin","it has no body"]),
 'boomy':  (lambda x,q,a:eq(x,('low',90+70*q,a)),["it's boomy","there's too much bass"]),
 # Boxy sits lower than honky in what engineers write, so the place depends on which one was said.
 'nasal':  (lambda x,q,a,say='':eq(x,('bell',320+260*q if 'boxy' in say else 600+800*q,a,1.)),["it sounds boxy","the mids are honky"]),
 'harsh':  (lambda x,q,a:eq(x,('bell',2300+1700*q,a,1.)),["it's harsh","it hurts my ears"]),
 'spiky':  (lambda x,q,a:spikes(x,1.2*a),["the cymbals and vocals get piercing when it's loud","some moments are harsh"]),
 'buried': (lambda x,q,a:eq(x,('bell',1800+1200*q,-a,.8)),["the vocal is buried","it sounds distant"]),
 'narrow': (lambda x,q,a:side(x,-a),["it feels narrow","it sounds small and mono"]),
 'peaky':  (lambda x,q,a:unlimit(x,1.2*a),[""]),
 'uneven': (lambda x,q,a:swing(x,.065*a),["it doesn't feel glued together","the level jumps around"]),
 'nothing':(lambda x,q,a:x,[""]),
}
def pick(k,s): return int(hashlib.sha256(f'{k}{s}'.encode()).hexdigest()[:8],16)/2**32      # the same songs always get the same damage
def loud(x,sec=25):
    e=(kw(x)**2).sum(1); n=sec*SR; c=np.r_[0,np.cumsum(e)]; d=c[n::4800]-c[:-n:4800]; i=int(np.argmax(d))*4800 if len(d) else 0; return x[i:i+n]
def save(p,x): sf.write(p,x.astype(np.float32),SR,subtype='FLOAT')
def make(songs,out):
    os.makedirs(out,exist_ok=True); man={}; files=sorted(p for p in glob.glob(songs+'/*') if re.search(r'\.(wav|flac|aiff?|mp3|m4a|ogg)$',p,re.I))
    # A third of the songs is hidden: never tune on them, and look at their score rarely.
    order=sorted(files,key=lambda p:pick('split',os.path.basename(p))); hidden=set(order[:len(order)//3])
    for i,p in enumerate(files):
        s=f'song{i:03d}'; x=match(loud(rd(p)),-20); save(f'{out}/{s}.ref.wav',x)
        for d,(f,say) in D.items():
            # Sizes run from barely there (1.2 dB) to bad (7 dB), and the middle one is about 2.9.
            q=pick(s,d); db=1.2*(7/1.2)**pick(s+'size',d); w=say[int(pick(d,s)*len(say))]
            y=match(f(x,q,db,w) if d=='nasal' else f(x,q,db),-20); save(f'{out}/{s}.{d}.wav',y*min(1,.98/np.abs(y).max()))
            man[f'{s}.{d}']=dict(song=s,kind=d,db=round(db,2),say=w,hidden=p in hidden)
    json.dump(man,open(out+'/manifest.json','w'),indent=1); print(len(man),'tests from',len(files),'songs,',len(hidden),'of them hidden')
WORD=re.compile(r'`([a-z-]+)(=[0-9.a-z]+)?`')
def call(L,*a):
    r=subprocess.run([L,*a,'--json'],capture_output=True,text=True)
    try: return json.loads(r.stdout)
    except ValueError: return {}
def one(t):
    """Looks up what they said, makes the first move once, and compares the result with the finished song."""
    L,T,name,v=t; tmp=tempfile.mkdtemp(); a,x=rd(f'{T}/{v["song"]}.ref.wav'),rd(f'{T}/{name}.wav'); move=None
    if v['say']:
        for m in (call(L,'means',v['say']).get('matches') or [])[:1]:
            g=WORD.search(m.get('first','')); move=g and g[1]+(g[2] or '')
    start=['start',f'{T}/{name}.wav','--out',tmp+'/s']; made=tmp+'/s/v1/audio/0001.wav'
    if move: call(L,*start,'--sound',move)
    if not os.path.exists(made): call(L,*start)
    f=score.against(a); o=dict(name=name,**v,move=move,before=f(x),after=f(rd(made))); shutil.rmtree(tmp); return o
def run(L,T,out,kinds=None,hidden=False):
    man=json.load(open(T+'/manifest.json')); J=[(L,T,n,v) for n,v in man.items() if v['hidden']==hidden and (not kinds or v['kind'] in kinds)]
    with cf.ProcessPoolExecutor(2,max_tasks_per_child=6) as ex: R=list(ex.map(one,J,chunksize=2))
    json.dump(R,open(out,'w'))
    for k,v in score.table(R).items(): print(f'{k:36s}{v[0]:7.1f}')
def compare(old,new):
    A,B=({r['name']:r for r in json.load(open(p))} for p in (old,new)); N=[n for n in A if n in B and A[n]['say']]; S=sorted({A[n]['song'] for n in N}); by={s:[n for n in N if A[n]['song']==s] for s in S}
    pct=lambda R,songs:100*sum(R[n]['before']['d']-R[n]['after']['d'] for s in songs for n in by[s])/sum(max(1,R[n]['before']['d']) for s in songs for n in by[s])
    rng=np.random.default_rng(1); g=[pct(B,s)-pct(A,s) for s in (rng.choice(S,len(S)) for _ in range(2000))]; lo,hi=np.percentile(g,[2.5,97.5])
    print(f'{pct(A,S):.1f} -> {pct(B,S):.1f} on {len(N)} tests from {len(S)} songs. With other songs the change would mostly land between {lo:+.1f} and {hi:+.1f}.'); print('Better, for real.' if lo>0 else 'Worse, for real.' if hi<0 else "Can't tell. Keep it only if there's another reason.")
if __name__=='__main__':
    a=sys.argv[1:]; hid='--hidden' in a; a=[x for x in a if x!='--hidden']
    if a[:1]==['make']: make(*a[1:3])
    elif a[:1]==['run']: run(*a[1:4],a[4].split(',') if len(a)>4 else None,hid)
    elif a[:1]==['compare']: compare(*a[1:3])
    else: print(__doc__)
