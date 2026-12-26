"""How far a version is from the finished song, counted in steps a person can just hear. 1 is about the smallest change listeners pick out in published tests.

Every part is in the same unit, so none needs a made-up weight:
  tone    broad EQ                      moves   level and hits going up and down, range by range
  ring    narrow whistles and hollows   dirt    sound that EQ, panning and level moves can't explain, as far as the music doesn't cover it
  smear   hits spread out in time       stereo  width, lean to one side, and phase between the sides, range by range and moment by moment
"""
import numpy as np
from readings import SR, lufs
E=np.array([20,60,120,200,300,400,510,630,770,920,1080,1270,1480,1720,2000,2320,2700,3150,3700,4400,5300,6400,7700,9500,12000,15500,20000]); K=len(E)-1
# one step in each reading's own unit
STEP=dict(tone=.5,ring=.7,moves=1.2,smear=2.5,dirt=.04,width=3.,lean=1.,phase=.3)
N,HOP=2048,512; F=np.fft.rfftfreq(N,1/SR); I=np.searchsorted(F,E); WIN=np.hanning(N+1)[:N].astype(np.float32)
# noise is covered when it's 14 dB under its neighbours, or 8 dB under in the bass, where it's harder to pick out
SPREAD=np.array([[10**(-(2.7 if j>i else 1.)*abs(i-j)) for j in range(K)] for i in range(K)])*10**-np.interp(E[:-1],[120,400],[.8,1.4])[:,None]
def frames(x,n,h,w):
    v=np.lib.stride_tricks.sliding_window_view(x.astype(np.float32),n,axis=0)[::h]; return np.fft.rfft(v*w,axis=-1)      # time, channel, frequency
def sums(P): return np.add.reduceat(P,I[:-1],axis=-1)[...,:K] if I[-1]>=P.shape[-1] else np.add.reduceat(P[...,:I[-1]],I[:-1],axis=-1)
def pool(v,w,p): return float(((w*np.abs(v)**p).sum()/(w.sum()+1e-30))**(1/p))      # above 2, short bad moments count for more than their share
def blur(x,n):
    if n<2: return x
    c=np.cumsum(np.concatenate([np.zeros_like(x[:1]),x]),0); return (c[n:]-c[:-n])/n
def line_up(a,b):
    """Undoes a small delay or a turned-over polarity of the whole song, which nobody can hear."""
    h=min(len(a),1<<18); j=(len(a)-h)//2; n=2*h; e=lambda x:np.diff(x[j:j+h].sum(1)); X=np.fft.rfft(e(a),n); Y=np.fft.rfft(e(b),n)      # five seconds from the middle, highs lifted so a bass filter's phase can't fool it
    c=np.fft.irfft(Y*np.conj(X),n); m=int(.05*SR); c=np.r_[c[-m:],c[:m+1]]; i=int(np.argmax(np.abs(c)))
    k=i-m
    if abs(c[i])<1.2*abs(c[m]): k=0
    b=b*np.sign(c[k+m]) if c[k+m]!=0 else b
    return (a[:len(a)-k],b[k:]) if k>=0 else (a[-k:],b[:len(b)+k])
class Song:
    def __init__(s,x):
        x=x*10**((-20-lufs(x))/20); s.X=X=frames(x,N,HOP,WIN); P=(X.real**2+X.imag**2); s.ch=sums(P); s.E=s.ch.sum(1); s.mean=s.E.mean(0)
        s.floor=s.mean.sum()*1e-6                                                 # about 60 dB under the song: below this nobody hears it
        c=X[:,0]*np.conj(X[:,1]); s.LR=sums(c.real)+1j*sums(c.imag)
        Z=frames(x,8192,4096,np.hanning(8192)); s.long=(Z.real**2+Z.imag**2).sum((0,1))
G24=np.geomspace(60,12000,184); F8=np.fft.rfftfreq(8192,1/SR)
def smooth(P,oct_):
    c=np.r_[0,np.cumsum(P)]; g=lambda f:np.interp(f,np.r_[F8-F8[1]/2,F8[-1]+F8[1]/2],c); lo,hi=G24*2**(-oct_/2),G24*2**(oct_/2); lo,hi=np.minimum(lo,G24-F8[1]*.75),np.maximum(hi,G24+F8[1]*.75); return (g(hi)-g(lo))/(hi-lo)
def compare(A,B):
    n=min(len(A.E),len(B.E)); o={}; fl=A.floor; ma,mb=A.mean+fl,B.mean+fl; w=ma**.23; w=w/w.sum()
    # tone: average level per range. Past about 12 dB a range is simply gone, so it stops counting for more
    d=10*np.log10(mb/ma); g=12*np.tanh(d/12); o['tone']=float(np.sqrt((w*g*g).sum())); o['bands']=[round(float(v),2) for v in d]
    # ring: the EQ curve in 1/24 octaves against itself in half octaves. A hollow is much harder to hear than a peak.
    q=lambda o_:10*np.log10((smooth(B.long,o_)+1e-9*B.long.max())/(smooth(A.long,o_)+1e-9*A.long.max())); r=q(1/24); k=np.ones(13)/13; r=r-np.convolve(np.pad(r,6,'edge'),k,'valid'); r=np.where(r>0,r,.4*r)
    o['ring']=float((np.abs(r)**4).mean()**.25)
    # moves: level against the finished song, range by range, once the average difference is out
    Ea=A.E[:n]+fl*.1+1e-3*A.mean; Eb=B.E[:n]*(A.mean/(B.mean+1e-30))+fl*.1+1e-3*A.mean; D=10*np.log10(Eb/Ea); W=(np.maximum(Ea,Eb))**.23; D=D-((W*D).sum(0)/W.sum(0))
    D=blur(D,4); W=blur(W,4); m=np.sqrt((W*D*D).sum(1)/W.sum(1)); o['moves']=pool(m,W.sum(1),3)
    # dirt: b explained by a through one 2x2 filter (EQ, width, pan) and a smooth gain per range, what's left counts as added
    XA,XB=A.X[:n],B.X[:n]; a0,a1=XA[:,0],XA[:,1]; g00=(np.abs(a0)**2).sum(0)+1e-9; g11=(np.abs(a1)**2).sum(0)+1e-9; g01=(np.conj(a0)*a1).sum(0); t=1e-4*(g00+g11); g00=g00+t; g11=g11+t; det=g00*g11-np.abs(g01)**2; H=[]; fit=np.empty_like(XB)
    for c in (0,1):
        y=XB[:,c]; p0=(np.conj(a0)*y).sum(0); p1=(np.conj(a1)*y).sum(0); h0=(g11*p0-g01*p1)/det; h1=(g00*p1-np.conj(g01)*p0)/det; H.append((h0,h1)); fit[:,c]=a0*h0.astype(np.complex64)+a1*h1.astype(np.complex64)
    PP=sums(np.abs(fit)**2)+1e-12; PB=sums((XB*np.conj(fit)).real); g=np.clip(PB/PP,0,4)
    left=np.maximum(sums(np.abs(XB)**2)-2*g*PB+g*g*PP,0).sum(1); M=(B.E[:n]@SPREAD.T)+fl
    h=np.log10(1+left/M).mean(1); o['dirt']=pool(h,np.ones(n),3); o['dirt_mean']=float(h.mean())
    # smear: how far the filter spreads a hit, in thousandths of a second, above 400 Hz
    f=F; z=[]
    for lo in (400,800,1600,3200,6400):
        i=(f>=lo)&(f<2*lo); t0=np.fft.fftfreq(N)*N/SR*1000; e=np.zeros(N)
        for c in (0,1):
            for h_ in H[c]: Y=np.zeros(len(F),complex); Y[i]=h_[i]*np.hanning(i.sum()); e+=np.abs(np.fft.ifft(np.r_[Y,np.zeros(N-len(F))]))**2*(g00[i].sum() if h_ is H[c][0] else g11[i].sum())
        Y=np.zeros(N,complex); Y[:len(F)][i]=np.hanning(i.sum()); e0=np.abs(np.fft.ifft(Y))**2; own=(e0*t0**2).sum()/e0.sum()
        c0=t0[int(np.argmax(e))]; z.append((np.sqrt(max(0,(e*np.clip(t0-c0,-20,20)**2).sum()/e.sum()-own*1.02)),A.mean[(E[:-1]>=lo*.9)&(E[:-1]<1.8*lo)].sum()**.23))
    z=np.array(z); o['smear']=float((z[:,0]*z[:,1]).sum()/z[:,1].sum())
    # stereo: width, lean and phase in blocks of a sixth of a second
    q=16; nb=n//q*q; bl=lambda v:v[:nb].reshape(nb//q,q,*v.shape[1:]).mean(1); r={}
    for k_,Z in (('a',A),('b',B)):
        L,R,C=bl(Z.ch[:,0]),bl(Z.ch[:,1]),bl(Z.LR); T=L+R+fl; mm=(L+R+2*C.real)/4; ss=(L+R-2*C.real)/4; r[k_]=(10*np.log10((ss+.02*mm+fl*.1)/(mm+.02*ss+fl*.1)),10*np.log10((L+.01*T)/(R+.01*T)),C.imag/np.sqrt(L*R+(.01*T)**2))
    W=bl(A.E+B.E)**.23; W=W*(bl(A.E+B.E)>fl); un=lambda j,s:pool(np.sqrt((W*((r['b'][j]-r['a'][j])/s)**2).sum(1)/(W.sum(1)+1e-30)),W.sum(1),3)
    o['width'],o['lean'],o['phase']=un(0,1),un(1,1),un(2,1)
    return o
def d(p):
    """All parts together, in steps. Under 1, most people wouldn't hear a difference."""
    return float(np.sqrt(sum((p[k]/s)**2 for k,s in STEP.items())))
def against(a):
    def f(b):
        n=min(len(a),len(b)); x,y=line_up(a[:n],b[:n])
        if len(x)==len(a) and f.ref is None: f.ref=Song(a)      # kept, so the second version of a song takes half the time
        p=compare(f.ref if len(x)==len(a) else Song(x),Song(y)); p['d']=d(p); return p
    f.ref=None; return f
def distance(a,b): return against(a)(b)
KO=['dull','bright','muddy','thin','boomy','nasal','harsh','spiky','buried','narrow','peaky','uneven']
def table(R,b='before',a='after',f=d):
    """Percent repaired. A test that starts under one step counts as one, so tiny damage can't turn into a huge percentage, and every kind weighs the same in ALL."""
    T=[(r['kind'],r['db'],f(r[b]),f(r[a])) for r in R]; pct=lambda v:100*sum(x[2]-x[3] for x in v)/max(1e-9,sum(max(1,x[2]) for x in v)); o={}
    for k in KO:
        v=[x for x in T if x[0]==k]
        if v: o[k]=(pct(v),np.mean([x[2] for x in v]),np.mean([x[3] for x in v]))
    say=[x for x in T if x[0] in KO and x[0]!='peaky']; o['ALL']=(np.mean([o[k][0] for k in o if k!='peaky']),np.mean([x[2] for x in say]),np.mean([x[3] for x in say]))
    for n,lo,hi in (('small',0,2),('medium',2,4),('large',4,99)): v=[x for x in say if lo<=x[1]<hi]; o[n]=(pct(v),np.mean([x[2] for x in v]),np.mean([x[3] for x in v]))
    o['worse by half a step or more, %']=(100*np.mean([x[3]>x[2]+.5 for x in say]),); z=[x[3] for x in T if x[0]=='nothing']
    if z: o['steps moved when nothing was wrong']=(np.mean(z),)
    return o
