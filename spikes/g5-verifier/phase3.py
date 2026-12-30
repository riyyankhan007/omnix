"""Layout differential and end-to-end runtime checks. Only run with pinned input."""
from pathlib import Path
import json
import subprocess
import sys

from check import check, run
from phase2 import reduce_graph
import layouts


def execute(name, source, *args):
    exe = Path(name+'.exe' if sys.platform=='win32' else name).resolve()
    result = subprocess.run([exe,*args],input=source.encode(),capture_output=True,timeout=15,check=True)
    check(not result.stderr,result.stderr)
    return result.stdout.decode().splitlines()


def differential(seed, count):
    corpus = list(layouts.generate(seed,count))
    programs = [(h+';'.join(ops)).encode() for h,_,ops in corpus]
    outcomes = run(programs)
    accepted = 0
    for index, ((header,fields,ops), (code,pc)) in enumerate(zip(corpus,outcomes)):
        valid = layouts.accepts(fields,ops)
        accepted += valid
        if valid != (code=='OK'):
            def mismatch(candidate):
                c = run([(header+';'.join(candidate)).encode()])[0][0]
                if c in ('EDGE','DEAD','LIMIT','LOOP'):
                    return False
                try:
                    return (c=='OK')!=layouts.accepts(fields,candidate)
                except (IndexError,KeyError):
                    return False
            small = reduce_graph(ops,mismatch)
            info = dict(seed=seed,index=index,original=programs[index].decode(),
                        reduced=header+';'.join(small),expected=valid,actual=[code,pc],
                        replay=f'python phase3.py {seed} {count}')
            Path(f'layout-failure-{seed}.json').write_text(json.dumps(info,indent=2))
            raise AssertionError(info)
    check(0<accepted<len(corpus),'coverage')
    print('layout seed',seed,'inputs',len(corpus),'accepted',accepted,'rejected',
          len(corpus)-accepted,'mismatches 0')
    return set(programs)


def mir():
    fixtures = [
        ('print("");',['']),
        ('let s="abc";print(s);print(len(s));',['abc','3']),
        ('let s="café";print(len(s));print(s);',['4','café']),
        ('let s="a";let t=s+"b";print(t);print(s);',['ab','a']),
        ('let a="abcdefghijklmnopqrstuvw";print(a+"xyz");',['abcdefghijklmnopqrstuvwxyz']),
        ('let xs=[4,5,6];print(xs[1]);print(len(xs));',['5','3']),
        ('var xs=[2];push(xs,9);print(xs[1]);',['9']),
        ('let a=[1];let b=[2];print(a[0]);print(b[0]);',['1','2']),
        ('let a=[1];let b=a;print(len(a));','LIST_ALIAS'),
        ('let a=["x"];print(len(a));','LOCAL'),
        ('let s="x";print(s=="x");','INSTRUCTION'),
        ('print(1+2);','INSTRUCTION'),
    ]
    for body,expected in fixtures:
        source = 'fn main(){'+body+'}'
        lines = execute('adapter',source)
        if isinstance(expected,str):
            check(lines[0].startswith('REJECT '+expected),(source,lines))
            continue
        check('ADVISORY OK' in lines,lines)
        ir = lines[0].removeprefix('IR ')
        header,body_ir = ir.split('|')
        ops = body_ir.split(';')
        spans=[l.split() for l in lines if l.startswith('SPAN ')]
        check(len(spans)==len(ops),lines)
        for i,(_,pc,line,col,offset) in enumerate(spans):
            check(i==int(pc) and 0<=int(offset)<len(source.encode()) and int(line)==1 and int(col)>0,spans)
        for l in lines:
            if l.startswith('LOCAL '):
                _,name,ty,*_ = l.split()
                check(f'let {name} {ty}' in header,lines)
        if 'ListInt' in header:
            check(any('LAST_USE_COPY' in l for l in lines) and 'allocation' in lines[1]
                  and 'mutation' in lines[1],lines)
        result=execute('integrated',ir)
        check(result[-1].startswith('OK '),result)
        g4=[l[3:] for l in lines if l.startswith('G4 ')]
        projected=[l[4:] for l in result if l.startswith('OUT ')]
        check(g4==projected==expected,(g4,projected,expected))
    print('G4 MIR -> typed verifier -> Gemini runtime: 8 output matches, 4 unsupported rejected')


def resources():
    prefix='v2 let a Resource;let b Resource;let c Resource|'
    branch='init a;open scope;alloc b;raise 7;close scope;drop a;ok;close scope;drop a;err'
    programs=[
        ('init a;mut h@1 a;edit h@1;end h@1;move a b;drop b;ok',[], 'OK','moves=1 edits=1','[1]'),
        ('open x;alloc a;move a b;share h@1 b;use h@1;end h@1;close x;ok',[], 'OK','moves=1','[1]'),
        ('open x;alloc a;open y;alloc b;alloc c;close y;close x;ok',[], 'OK','regions=2','[3, 2, 1]'),
        ('open x;alloc a;close x;open x;alloc a;close x;err',[], 'ERR','regions=2','[1, 2]'),
        ('init a;drop a;init a;drop a;ok',[], 'OK','allocations=2','[1, 2]'),
        (branch,[],'OK','regions=1','[2, 1]'),
        (branch,['--raise'],'ERR','regions=1','[2, 1]'),
        (branch,['--deny'],'ALLOC','regions=1','[2, 1]'),
    ]
    for code,args,status,fragment,drops in programs:
        result=execute('integrated',prefix+code,*args)[-1]
        check(result.startswith(status+' ') and fragment in result and result.endswith('drops='+drops),result)
        print('trace',result)
    traps='v2 let a Resource;let b Resource;let xs ListInt;let i Int;let dst Int|open x;alloc a;open y;alloc b;list xs;const i 0;at xs i dst;drop xs;close y;close x;ok'
    result=execute('integrated',traps)[-1]
    check(result.startswith('BOUNDS ') and result.endswith('drops=[2, 1, 3]'),result)
    for code,status in [
        ('init a;raise 4;drop a;ok;err','LEAK'),
        ('open x;alloc a;share r@1 a;close x;end r@1;err','ALIAS'),
        ('init a;move a b;drop a;err','UNINIT'),
        ('open x;alloc a;return a;close x;ok','ESCAPE')]:
        lines=execute('integrated',prefix+code)
        check(len(lines)==1 and lines[0].startswith('REJECT '+status), lines)
    negative=[
        ('let a String|text a xff;drop a;ok','ENCODING'),
        ('let a String|text a x6;drop a;ok','ENCODING'),
        ('let a String;let b String|text a x61;mut r@1 a;clone_text a b;ok','ALIAS'),
        ('let xs ListInt;let v Int;let d Unit|list xs;const v 1;share r@1 xs[v];append xs v d;ok','ALIAS'),
        ('let a String;let b Bool|text a x;str_len a b;ok','TYPE'),
    ]
    for body,code in negative:
        check(run([('v2 '+body).encode()])[0][0]==code,body)
    hidden = execute('integrated',prefix+'init a;raise 4;drop a;ok;send a;err')
    check(hidden[0].startswith('RUNTIME_SUBSET allocations=0'),hidden)
    print('9 lifecycle paths including nested trap, 4 rejection-before-run and 5 typed negatives')


if __name__=='__main__':
    if len(sys.argv)>1:
        differential(int(sys.argv[1]),int(sys.argv[2]))
    else:
        unique=differential(7123,1000)|differential(98341,1000)
        print('distinct layout programs',len(unique))
        mir()
        resources()
