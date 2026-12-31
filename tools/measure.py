#!/usr/bin/env python3
"""A tiny CLAP host that measures real plugins. Linux and macOS.

measure.py route <source.clap> <receiver.clap> <port> <block> <live|bounce>
    The receiver's volume, <port>, is closed by the source's gate. Prints the latency that each reports, and by how many
    samples the receiver falls silent later than that. A synth reads its volume only now and then, so expect a spread.
measure.py solo <plugin.clap> <block> <live|bounce> <out.f32>
    Plays notes without a route and stores the left channel. Two builds of a synth that renders the same each time must
    give the same file.
"""
import ctypes as C, sys, random, os, time, json, struct, math
P=C.c_void_p; U=C.c_uint32; S=C.c_char_p; F=C.CFUNCTYPE
class Entry(C.Structure): _fields_=[("v",U*3),("init",F(C.c_bool,S)),("deinit",F(None)),("get_factory",F(P,S))]
class Desc(C.Structure): _fields_=[("v",U*3),("id",S),("name",S)]
class Host(C.Structure): _fields_=[("v",U*3),("data",P),("name",S),("vendor",S),("url",S),("version",S),("get_ext",F(P,P,S)),("restart",F(None,P)),("process",F(None,P)),("callback",F(None,P))]
class Plugin(C.Structure): _fields_=[("desc",P),("data",P),("init",F(C.c_bool,P)),("destroy",F(None,P)),("activate",F(C.c_bool,P,C.c_double,U,U)),("deactivate",F(None,P)),("start",F(C.c_bool,P)),("stop",F(None,P)),("reset",F(None,P)),("process",F(C.c_int32,P,P)),("get_ext",F(P,P,S)),("on_main",F(None,P))]
class Factory(C.Structure): _fields_=[("count",F(U,P)),("desc",F(C.POINTER(Desc),P,U)),("create",F(C.POINTER(Plugin),P,C.POINTER(Host),S))]
class Audio(C.Structure): _fields_=[("d32",P),("d64",P),("ch",U),("lat",U),("mask",C.c_uint64)]
class In(C.Structure): _fields_=[("ctx",P),("size",F(U,P)),("get",F(P,P,U))]
class Out(C.Structure): _fields_=[("ctx",P),("push",F(C.c_bool,P,P))]
class Header(C.Structure): _fields_=[("size",U),("time",U),("space",C.c_uint16),("type",C.c_uint16),("flags",U)]
class Transport(C.Structure): _fields_=[("h",Header),("flags",U),("beats",C.c_int64),("secs",C.c_int64),("tempo",C.c_double),("tinc",C.c_double),("loops",C.c_int64*4),("bar",C.c_int64),("barn",C.c_int32),("num",C.c_uint16),("den",C.c_uint16)]
class Process(C.Structure): _fields_=[("steady",C.c_int64),("frames",U),("transport",C.POINTER(Transport)),("ain",P),("aout",C.POINTER(Audio)),("nin",U),("nout",U),("ein",C.POINTER(In)),("eout",C.POINTER(Out))]
class Stream(C.Structure): _fields_=[("ctx",P),("fn",F(C.c_int64,P,P,C.c_uint64))]
class State(C.Structure): _fields_=[("save",F(C.c_bool,P,C.POINTER(Stream))),("load",F(C.c_bool,P,C.POINTER(Stream)))]
class NoteEv(C.Structure): _fields_=[("h",Header),("id",C.c_int32),("port",C.c_int16),("ch",C.c_int16),("key",C.c_int16),("vel",C.c_double)]
class Lat(C.Structure): _fields_=[("get",F(U,P))]
class Render(C.Structure): _fields_=[("hard",F(C.c_bool,P)),("set",F(C.c_bool,P,C.c_int32))]
nop=F(None,P)(lambda h:None); ge=F(P,P,S)(lambda h,i:None)
host=Host((U*3)(1,2,2),None,b"test",b"",b"",b"1",ge,nop,nop,nop)
RW=F(C.c_int64,P,P,C.c_uint64); keep=[]
class Synth:
    def __init__(s,path,N,offline,xmod=None):
        s.N=N; s.name=path.rstrip("/").split("/")[-1][:-5]
        lib=path if os.path.isfile(path) else f"{path}/Contents/MacOS/{s.name}"
        e=Entry.in_dll(C.CDLL(lib),"clap_entry"); assert e.init(path.encode())
        fp=e.get_factory(b"clap.plugin-factory"); f=C.cast(fp,C.POINTER(Factory)).contents
        pp=f.create(fp,C.byref(host),f.desc(fp,0).contents.id); s.p=pp.contents; s.a=C.cast(pp,P); keep.extend([e,f,pp])
        assert s.p.init(s.a)
        if xmod:
            st=C.cast(s.p.get_ext(s.a,b"clap.state"),C.POINTER(State)).contents; out=bytearray()
            def w(_,b,k): out.extend(C.string_at(b,k)); return k
            assert st.save(s.a,C.byref(Stream(None,RW(w)))); raw=bytes(out); i=raw.find(b'{'); d=json.loads(raw[i:])
            d["fields"]["xmod"]=json.dumps(json.dumps(dict(xmod,format=1,name=s.name)))
            body=json.dumps(d).encode(); data=struct.pack("<Q",len(body))+body if i==8 else body; pos=[0]
            def r(_,b,k):
                c=data[pos[0]:pos[0]+k]; C.memmove(b,c,len(c)); pos[0]+=len(c); return len(c)
            assert st.load(s.a,C.byref(Stream(None,RW(r))))
        assert C.cast(s.p.get_ext(s.a,b"clap.render"),C.POINTER(Render)).contents.set(s.a,int(offline))
        assert s.p.activate(s.a,48000.0,1,N) and s.p.start(s.a)
        s.lat_=C.cast(s.p.get_ext(s.a,b"clap.latency"),C.POINTER(Lat)).contents.get; s.first=s.lat_(s.a)
        s.bufs=[(C.c_float*N)() for _ in range(2)]; s.ptrs=(P*2)(*[C.addressof(b) for b in s.bufs]); s.au=Audio(C.addressof(s.ptrs),None,2,0,0)
        s.evs=[]; s.ein=In(None,F(U,P)(lambda x:len(s.evs)),F(P,P,U)(lambda x,i:C.addressof(s.evs[i]))); s.eout=Out(None,F(C.c_bool,P,P)(lambda x,e:True)); s.out=[]
    def lat(s): return s.lat_(s.a)
    def run(s,n,evs,t):
        N=s.N; s.evs=evs; pr=Process(n*N,N,C.pointer(t),None,C.pointer(s.au),0,1,C.pointer(s.ein),C.pointer(s.eout)); assert s.p.process(s.a,C.byref(pr))!=0
        s.out.extend(s.bufs[0])
    def end(s): s.p.stop(s.a); s.p.deactivate(s.a); s.p.destroy(s.a)
def ev(on,key): return NoteEv(Header(C.sizeof(NoteEv),0,0,0 if on else 1,0),-1,0,0,key,0.8)
def play(synths,events,N,secs,live):
    """The song only starts once every instrument has booted, as a DAW would after loading."""
    t=Transport(); t.h=Header(C.sizeof(Transport),0,0,9,0); t.tempo=120.0; random.seed(1)
    boot=int(9*48000/N); began=time.time()
    for n in range(-boot,int(secs*48000/N)):
        t.flags=0b10111 if n>=0 else 0b00111; t.secs=int(max(n,0)*N/48000*(1<<31))
        if n==0:
            for s in synths: s.out=[]
            t0=time.time()
        jobs=[(s,e.get(n,[])) for s,e in zip(synths,events)]
        if random.random()<.5: jobs.reverse()
        for s,e in jobs: s.run(max(n,0),e,t)
        if live or n<0: time.sleep(max(0,began+(n+boot)*N/48000-time.time()))
    return secs/(time.time()-t0)
mode=sys.argv[1]
if mode=="solo":
    N=int(sys.argv[3]); live=sys.argv[4]=="live"; s=Synth(sys.argv[2],N,not live); at=lambda x:int(x*48000/N)
    e={}
    for k,key in enumerate([48,55,60,64,67,72]): e.setdefault(at(.5+k*.4),[]).append(ev(True,key)); e.setdefault(at(.8+k*.4),[]).append(ev(False,key))
    x=play([s],[e],N,4,live); open(sys.argv[5],"wb").write(struct.pack(f"<{len(s.out)}f",*s.out)); print(f"{s.name} block {N} {sys.argv[4]} latency {s.first}/{s.lat()} speed x{x:.1f} peak {max(map(abs,s.out)):.3f}"); s.end(); sys.exit()
src,dst,port,N,live=sys.argv[2],sys.argv[3],sys.argv[4],int(sys.argv[5]),sys.argv[6]=="live"
ids=[os.urandom(16).hex() for _ in range(2)]
route={"id":"1","from":{"instance":ids[0],"port":"xmod.gate"},"to":{"instance":ids[1],"port":port},"depth":-1000.0,"curve":{"shape":"Linear","inverted":False},"muted":False}
b=Synth(dst,N,not live,{"id":ids[1],"routes":[route]}); a=Synth(src,N,not live,{"id":ids[0],"routes":[]})
at=lambda x:int(x*48000/N); ea={}; eb={}; hits=[4+k for k in range(6)]
for h in hits: ea[at(h)]=[ev(True,60)]; ea[at(h+.3)]=[ev(False,60)]; eb[at(h-.25)]=[ev(True,48)]; eb[at(h+.25)]=[ev(False,48)]
x=play([a,b],[ea,eb],N,10,live); lat=b.lat(); W=16; got=[]
for h in hits:
    z=at(h)*N+lat; before=max(map(abs,b.out[z-1200:z-400])) if z>1200 else 0
    j=next((j for j in range(-600,4000,W) if max(map(abs,b.out[z+j:z+j+240]))<.2*before),None); got.append(j)
print(f"{a.name}->{b.name} block {N} {sys.argv[6]} x{x:.1f} latency source {a.lat()} receiver at load {b.first}, now {lat}; silenced after (samples) {got}",flush=True)
a.end(); b.end()
