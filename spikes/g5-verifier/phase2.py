"""Phase 2 acceptance observations. Run from this directory after building."""
import json
from pathlib import Path
import subprocess
import sys

import cfg_model as model
from check import check, report, replay, run

SEEDS = (51731, 89512)


def verifier(ops):
    return run([(model.HEADER + ';'.join(ops)).encode()])[0]


def reduce_graph(ops, fails):
    """Delete data operations while repairing every absolute edge."""
    i = 0
    while i < len(ops):
        if ops[i].split()[0] in ('if','invoke','goto','raise','repeat','ok','err'):
            i += 1
            continue
        trial = []
        for pc, op in enumerate(ops):
            if pc == i:
                continue
            words = op.split()
            edges = {'if': 1, 'goto': 1, 'raise': 1, 'repeat': 1, 'invoke': 2}
            for j in range(1, edges.get(words[0], 0)+1):
                target = int(words[-j])
                words[-j] = str(target - (target > i))
            trial.append(' '.join(words))
        if fails(trial):
            ops = trial
            i = 0
        else:
            i += 1
    return ops


def differential(seed, count):
    graphs = list(model.generate(seed, count))
    programs = [(model.HEADER+';'.join(g)).encode() for g in graphs]
    results = run(programs)
    accepted = 0
    for index, (ops, observed) in enumerate(zip(graphs, results)):
        expected = model.accepts(ops)
        accepted += expected
        if (observed[0]=='OK') != expected:
            def mismatch(candidate):
                code = verifier(candidate)[0]
                return (code not in ('EDGE','DEAD','LOOP','LIMIT') and
                        model.accepts(candidate) != (code=='OK'))
            small = reduce_graph(ops, mismatch)
            failure = dict(seed=seed, index=index, expected=expected, actual=observed,
                           original=model.HEADER+';'.join(ops),
                           reduced=model.HEADER+';'.join(small),
                           replay=f'python phase2.py {seed} {count}')
            Path(f'cfg-failure-{seed}.json').write_text(json.dumps(failure, indent=2))
            raise AssertionError(failure)
    check(0 < accepted < count, 'expected positive and negative coverage')
    print('CFG seed', seed, 'graphs', count, 'accepted', accepted, 'rejected', count-accepted,
          'mismatches 0')
    return set(programs)


def adapter():
    exe = Path('adapter.exe' if sys.platform=='win32' else 'adapter').resolve()
    fixtures = [
        ('fn main(){print(42);}', ['42']),
        ('fn main(){let x=true;let y=x;print(y);print(false);}', ['true','false']),
        ('fn main(){\n let n=123;\n print(n);print(n);\n}', ['123','123']),
        ('fn main(){let a=42;print(a);print(true);}', ['42','true']),
        ('fn main(){print(1+2);}', 'INSTRUCTION'),
        ('fn main(){print("text");}', 'LOCAL'),
        ('fn main(){var x=1;x=2;print(x);}', 'LOCAL'),
        ('fn main(){if true {print(1);}else{print(2);}}', 'SIGNATURE_OR_CFG'),
        ('fn main(){print(missing);}', 'FRONTEND'),
    ]
    for source, expected in fixtures:
        lines = subprocess.check_output([exe], input=source.encode(), timeout=10).decode().splitlines()
        if isinstance(expected, str):
            check(lines[0].startswith('REJECT '+expected), (source, lines))
            continue
        check('ADVISORY OK' in lines, lines)
        ir = lines[0].removeprefix('IR ')
        check(run([ir.encode()])[0][0]=='OK', ir)
        code = ir.split('|')[1].split(';')
        spans = [l.split()[1:] for l in lines if l.startswith('SPAN ')]
        check(len(spans)==len(code), spans)
        values, printed = {}, []
        for pc, (ins, span) in enumerate(zip(code, spans)):
            idx, line, col, offset = map(int, span)
            prefix = source[:offset]
            check((idx,line,col)==(pc,1+prefix.count('\n'),1+len(prefix.split('\n')[-1])), span)
            op, *args = ins.split()
            if op=='const':
                values[args[0]] = args[1]
            elif op=='copy':
                values[args[1]] = values[args[0]]
            elif op=='output':
                printed.append(values[args[0]])
            else:
                check(op=='ok', ins)
        production = [l[3:] for l in lines if l.startswith('G4 ')]
        check(production == printed == expected, (source, printed, lines))
    print('MIR comparisons 4 matched, 5 unsupported or invalid rejected')


def main():
    examples = json.loads(Path('counterexamples.json').read_text())
    for witness in examples:
        check(' '.join(run([witness['original'].encode()])[0]) == witness['current'], witness)
    print('archived semantic witnesses', len(examples))
    rows = [line.split('|',2) for line in Path('typed_cases.txt').read_text().splitlines()
            if line and not line.startswith('#')]
    inputs = [p.encode() for _,_,p in rows]
    check(len(set(inputs)) == len(rows), 'duplicate input')
    for row, result in zip(rows, run(inputs)):
        check(result[0]==row[0], (row,result))
    print('Phase 2 cases',len(rows),'positive',sum(r[0]=='OK' for r in rows))
    boundaries = [
        ('v2 '+';'.join(f'let p{i} Resource' for i in range(65))+'|ok','LIMIT'),
        ('v2 arg x Int|'+';'.join(f'share q{i}@1 x' for i in range(65))+';ok','LIMIT'),
        ('v2 let a Int|'+';'.join(f'open r{i}' for i in range(13))+';ok','LIMIT'),
        ('v2 arg p Int|share r@999999999999999999999999 p;ok','NUMBER'),
        ('v2 let x Int|goto 400','EDGE'),
        ('v2 let x Int|init x;repeat 900 0;ok','LOOP'),
        ('v2 let x Int|init x;repeat 1 9;ok','LOOP'),
        ('v2 let x Int|init x;ok;ok','DEAD'),
    ]
    branch = ';'.join(f'if {i*2+2};init p{i}' for i in range(11))
    boundaries.append(('v2 '+';'.join(f'let p{i} Int' for i in range(11))+'|'+branch+';ok','LIMIT'))
    for ir, expected in boundaries:
        check(run([ir.encode()])[0][0]==expected, ir)
    print('boundary checks',len(boundaries))
    ir = b'v2 arg p Int|share audit@1 p;end audit@1;ok'
    evidence = report(ir)
    check(evidence['status']=='accepted' and replay(ir,evidence), evidence)
    for key in evidence:
        check(not replay(ir, {**evidence,key:None}), key)
    check(not replay(ir.replace(b'Int',b'Bool'),evidence),'stale type')
    print('typed artifact replay and tamper checks passed')
    # Exercise reduction against a real double destruction, not a fictitious mismatch.
    reduced = reduce_graph(['init tmp','read tmp','drop tmp','drop tmp','ok'],
                           lambda x: verifier(x)[0]=='UNINIT' and x.count('drop tmp')==2
                           and 'init tmp' in x)
    check(reduced==['init tmp','drop tmp','drop tmp','ok'], reduced)
    adapter()
    if len(sys.argv)>1:
        differential(int(sys.argv[1]),int(sys.argv[2]))
    else:
        unique = set()
        for seed in SEEDS:
            unique |= differential(seed, 1200)
        print('distinct CFG inputs across both seeds', len(unique))


if __name__ == '__main__':
    main()
