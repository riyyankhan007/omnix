"""Single entry point for the three-host matrix and local checks."""
import os
from pathlib import Path
import shlex
import subprocess
import sys

HERE = Path(__file__).resolve().parent
os.chdir(HERE)


def execute(*args, **kwargs):
    return subprocess.run(args, check=True, timeout=180, **kwargs)


def build(name, *args):
    flags = shlex.split(os.environ.get('ASTRA_RUSTFLAGS', ''))
    execute('rustc', '--edition', '2021', '-Dwarnings', *flags, *args, name+'.rs')


def python(*args, **kwargs):
    return execute(sys.executable, *args, **kwargs)


if __name__ == '__main__':
    execute('rustc', '-V')
    print(sys.version, flush=True)
    build('verify')
    build('lifecycle', '-C', 'panic=unwind')
    execute('rustc', '--edition', '2021', '--crate-type', 'rlib', '--crate-name',
            'omnix_compiler', '../../crates/omnix-compiler/src/lib.rs', '-o',
            'libomnix_compiler.rlib')
    build('adapter', '--extern', 'omnix_compiler=libomnix_compiler.rlib')
    python('check.py')
    python('check.py', '89012', '3000')
    python('phase2.py')
    python('gemini.py', '--runtime-only')
    build('integrated', '--extern', 'runtime=libruntime.rlib')
    python('phase3.py')
    artifact = 'phase2-report.json'
    ir = 'v2 let value Resource|init value;drop value;ok'
    with open(artifact, 'wb') as out:
        python('check.py', 'report', ir, stdout=out)
    python('check.py', 'replay', ir, artifact)
    lifecycle = HERE / ('lifecycle.exe' if os.name=='nt' else 'lifecycle')
    result = execute(lifecycle, capture_output=True, text=True)
    if 'cleanup failed' not in result.stderr or len(result.stdout.splitlines()) != 9:
        raise AssertionError(result)
    print(result.stdout, end='')
    print('9 lifecycle traces matched including expected caught cleanup panic')
