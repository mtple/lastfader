"""A stand-in for a musician. They know how the finished song should sound, and say the one or two things that bother them most.

  musician.py <finished song> <log.json> <version>      run it on the mix first, then on each version

It lets a fresh Claude master a song in conversation with nobody around. The Claude must not look at the finished song or the log.
"""
import json, os, random, sys
import numpy as np
from readings import bands, kw, match, rd, spec
import score
R={'low':(0,3),'lowmid':(3,6),'mid':(6,12),'upper':(12,19),'high':(19,25)}
# region: (too much, too little)
SAY={'low':(["the bottom end is too boomy","there's too much bass, it's kind of woofy","the low end is swallowing everything"],["it's a bit thin down low","there's no weight to it","where did the bass go"]),
 'lowmid':(["it's muddy","it feels cloudy, like there's a blanket on it","kind of thick and murky in the middle"],["it sounds hollow, no body","it lost its warmth","it's thin, like cold"]),
 'mid':(["it sounds boxy","kind of honky, like it's in a cardboard box","there's this nasal thing going on"],["the middle feels scooped out","the guitars and stuff kinda disappear"]),
 'upper':(["it's harsh, it hurts a little","it's really in my face, kind of shouty","the vocals and guitars are piercing"],["the vocal is kind of buried","it feels far away, like I'm in the next room","it's not cutting through"]),
 'high':(["it's too bright","the cymbals are too much, too much treble","it's all fizzy on top"],["it sounds dull","there's no air, no sparkle","it's dark, like someone turned the treble down"]),
 'width':(["it's too wide, the middle feels empty"],["it feels narrow, kind of mono","I want it to open up left and right more"]),
 'time':(["the level jumps around, it doesn't feel glued","it's not sitting together"],["it's lost its life, feels flat","the hits got squashed"])}
def tone(x):
    f,L,Q=spec(x); part=lambda Z:np.array([10*np.log10((np.abs(Z[(f>=a)&(f<b)])**2).sum()+1e-9) for a,b in ((20,200),(200,2000),(2000,15500))]); return (bands(L,f)+bands(Q,f)).mean(1),(part(L+Q),part(L-Q))
def problems(ref,x):
    n=min(len(ref),len(x)); a,b=match(ref[:n],-20),match(x[:n],-20); o={}
    A,ma=tone(a); B,mb=tone(b); v=10*np.log10((B+1e-10)/(A+1e-10)); w=(A+1e-12)**.23
    for k,(i,j) in R.items(): o[k]=float((w[i:j]*v[i:j]).sum()/w[i:j].sum())
    wd=(mb[1]-mb[0])-(ma[1]-ma[0]); o['width']=float(np.clip(wd[1:],-12,12).mean())*.5
    def sw(z):
        e=(kw(z)**2).sum(1); n=4800; l=10*np.log10(e[:len(e)//n*n].reshape(-1,n).mean(1)+1e-12); return np.percentile(l,90)-np.percentile(l,20)
    o['time']=float(sw(b)-sw(a))*.7
    return o
def speak(o,rng,was=None,n=2,said=()):
    big=sorted(((abs(v),k,v) for k,v in o.items() if abs(v)>.9),reverse=True)[:n]
    if not big: return rng.choice(["yes, that's it. I love it","that's the one","perfect, that sounds finished"]),True
    out=[]; voiced=speak.said=[]
    for m,k,v in big:
        s=rng.choice(SAY[k][0 if v>0 else 1]); lead=''
        if was and k in said:
            if was[k]*v<0: lead=rng.choice(["ok now you went too far, ","now it's the opposite, "])
            elif m<abs(was[k])-.5: lead=rng.choice(["better, but still: ","getting there, but "])
            else: lead=rng.choice(["still the same thing: ","nope, still "])
        voiced.append(k); out.append(lead+s+(' (just a little)' if m<1.6 else ' (a lot)' if m>4 else ''))
    return '. also '.join(out),False
if __name__=='__main__':
    finished,where,version=sys.argv[1:4]; log=json.load(open(where)) if os.path.exists(where) else []; ref,x=rd(finished),rd(version); o=problems(ref,x); speak.said=[]
    words,done=speak(o,random.Random(f'{finished}{len(log)}'),log[-1]['problems'] if log else None,2 if log else 1,log[-1]['said'] if log else [])
    log.append(dict(version=version,problems=o,said=list(speak.said),words=words,done=done,steps_away=score.distance(ref[:len(x)],x[:len(ref)])['d'])); json.dump(log,open(where,'w'),indent=1); print(words)
