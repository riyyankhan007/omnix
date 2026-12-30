"""Regression, model differential, structured mutation and assurance replay."""
import hashlib
import json
import os
from pathlib import Path
import random
import subprocess
import sys

import model

EXE = Path('verify.exe' if os.name == 'nt' else 'verify').resolve()
SEED = 50731


def check(condition, context):
    if not condition:
        raise AssertionError(context)


def run(lines):
    payload = b'\n'.join(lines) + b'\n'
    out = subprocess.run([EXE], input=payload, capture_output=True, timeout=30, check=True)
    results = out.stdout.decode('ascii').splitlines()
    check(len(results) == len(lines) and not out.stderr, results[:3])
    return [tuple(row.split()) for row in results]


def digest(data):
    return hashlib.sha256(data).hexdigest()


def report(ir):
    check(b'\n' not in ir and b'\r' not in ir, 'one record only')
    code, pc = run([ir])[0]
    passed = code == 'OK'
    typed = ir.startswith(b'v2 ')
    assumptions = ['trusted translator', 'explicit loan ends', 'atomic infallible drops']
    if typed:
        assumptions.extend(['trusted invoke contracts', 'checked indices', 'fixed lexical cleanup'])
    else:
        assumptions.append('loan names refer to latest binding')
    return dict(ir_sha256=digest(ir), version='astra-0.2', dialect='typed' if typed else 'legacy',
                verifier_sha256=digest(EXE.read_bytes()),
                status='accepted' if passed else 'rejected',
                verified_invariants=['initialized reads', 'exclusive loan exclusion',
                                     'explicit exit cleanup', 'region confinement'] if passed else [],
                failed_obligations=[] if passed else [dict(code=code, instruction=int(pc))],
                unsupported_constructs=[int(pc)] if code == 'UNSUPPORTED' else [],
                assumptions=assumptions,
                evidence=dict(static='bounded IR analysis', proven=[], runtime_monitored=[],
                              test_observations=['verifier executed'],
                              unknown=['lowering correctness', 'termination', 'FFI']))


def replay(ir, artifact):
    return json.dumps(artifact, sort_keys=True) == json.dumps(report(ir), sort_keys=True)


def minimize(items, bad):
    size = max(1, len(items)//2)
    while size:
        i = 0
        while i+size <= len(items):
            trial = items[:i]+items[i+size:]
            if bad(trial):
                items = trial
            else:
                i += 1
        size //= 2
    return items


def differential(seed, count):
    rng = random.Random(seed)
    programs = [model.generate(rng) for _ in range(count)]
    accepted = 0
    for index, (p, result) in enumerate(zip(programs, run([p.encode() for p in programs]))):
        expected = model.accepts(p)
        accepted += expected
        if expected != (result[0] == 'OK'):
            def bad(parts):
                ir = ';'.join(parts+[p.split(';')[-1]])
                return model.accepts(ir) != (run([ir.encode()])[0][0] == 'OK')
            mini = minimize(p.split(';')[:-1], bad)+[p.split(';')[-1]]
            failure = dict(seed=seed, index=index, program=p, expected=expected,
                           observed=result, reduced=';'.join(mini),
                           replay=f'python check.py {seed} {count}')
            Path('mismatch.json').write_text(json.dumps(failure, indent=2))
            raise AssertionError(failure)
    print('model', seed, count, 'accepted', accepted, 'rejected', count-accepted, 'mismatches 0')


def fuzz(seed):
    rng = random.Random(seed)
    samples = []
    for _ in range(200):
        n = rng.randrange(300, 4000)
        prefix = 'array 1 1;' * rng.randrange(12)
        for inst in (f'goto {n}', f'array {n} {n-1}', f'read v{n}', f'end r{n}',
                     'init z;drop z;read z', 'share a p;end a;use a',
                     'init z;mut a z;share b z', f'op{n}', 'if -1', 'goto 0;ok'):
            samples.append((prefix+inst+';ok').encode())
        samples.append(prefix.encode()+b'\xff'+rng.randbytes(8).hex().encode())
    samples += [b'', b'ok\x00', b'init v;'*257+b'ok', b'array '+b'9'*4000+b' 1;ok']
    # Each optional initialization doubles the number of reachable states.
    branching = ''.join(f'if {2*i+2};init {p};' for i,p in enumerate(
        ['x.a','x.b','y.a','y.b','z','v','w','t']))
    limit = (branching+'read p;'*40+'ok').encode()
    check(run([limit])[0][0] == 'LIMIT', 'state budget')
    check(run([b'x'*9000])[0][0] == 'LIMIT', 'frame budget')
    try:
        results = run(samples)
        for data, result in zip(samples, results):
            check(result[0] != 'OK', data)
    except (AssertionError, subprocess.SubprocessError):
        def crashed(data):
            try:
                run([data])
                return False
            except (AssertionError, subprocess.SubprocessError):
                return True
        for data in samples:
            if crashed(data) or run([data])[0][0] == 'OK':
                # Preserve the original validity oracle for silent acceptance.
                mini = minimize(data, crashed) if crashed(data) else data
                Path('fuzz-failure.json').write_text(json.dumps(
                    dict(seed=seed, original=data.hex(), reduced=mini.hex())))
                break
        raise
    print('malformed and budget checks', len(samples)+2)


def suite():
    rows = [line.split('|') for line in Path('cases.txt').read_text().splitlines()
            if line and not line.startswith('#')]
    inputs = [row[2].encode() for row in rows]
    check(len(set(inputs)) == len(rows) >= 150, 'duplicate or missing cases')
    for row, (code, pc) in zip(rows, run(inputs)):
        check(row[0] == code and pc.isdecimal(), (row, code, pc))
    print('regressions', len(rows), 'positive', sum(r[0]=='OK' for r in rows))
    ir = b'init x;drop x;ok'
    evidence = report(ir)
    check(replay(ir, evidence), 'valid report')
    for key in evidence:
        check(not replay(ir, {**evidence, key: None}), key)
    check(not replay(b'ok', evidence), 'stale IR')
    check(not replay(ir, {**evidence, 'version': 'old'}), 'stale version')
    check(report(b'unsafe')['unsupported_constructs']==[0], 'unsupported')
    check(report(b'init z;ok')['failed_obligations']==[dict(code='LEAK',instruction=1)], 'location')
    print('artifact replay, tampering, freshness and diagnostic checks passed')


if __name__ == '__main__':
    if sys.argv[1:2] == ['report']:
        print(json.dumps(report(sys.argv[2].encode()), indent=2))
    elif sys.argv[1:2] == ['replay']:
        check(replay(sys.argv[2].encode(), json.loads(Path(sys.argv[3]).read_bytes())), 'stale or altered')
    else:
        seed, count = map(int, sys.argv[1:] or [SEED, 2000])
        suite()
        fuzz(seed)
        differential(seed, count)
