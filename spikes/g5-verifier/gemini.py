"""Extract only the pinned Rust library sources, never build scripts."""
import os
from pathlib import Path
import subprocess
import tempfile

PIN = '845f8e212be67146d1b3b9fcee65af182b945995'
ROOT = Path(__file__).resolve().parents[2]
INPUT = Path(os.environ.get('GEMINI_GIT', ROOT))


def source(crate, module):
    spec = f'{PIN}:spikes/g5-{crate}/src/{module}.rs'
    return subprocess.check_output(['git','-C',INPUT,'show',spec]).decode()


def libraries(bridge=False, optimized=False, runtime_only=False):
    modules = dict(runtime='lib collections string owned rc region ffi_contract',
                   optimization='lib passes ir interp')
    with tempfile.TemporaryDirectory() as work:
        for crate, names in modules.items():
            if crate=='optimization' and runtime_only:
                continue
            folder = Path(work)/crate
            folder.mkdir()
            for module in names.split():
                data = source(crate,module)
                if bridge and module=='passes':
                    # One explicit build correction for the optimizer audit only.
                    lines = data.splitlines(keepends=True)
                    old = 'consts.insert(d, v);'
                    if old not in lines[186]:
                        raise ValueError('unexpected upstream content')
                    lines[186] = lines[186].replace(old,'consts.insert(d, *v);')
                    data = ''.join(lines)
                (folder/(module+'.rs')).write_bytes(data.encode())
            subprocess.run(['rustc','--edition','2021','--crate-name',crate,
                            '--crate-type','rlib',folder/'lib.rs','-o',f'lib{crate}.rlib',
                            *(['-O','-Coverflow-checks=yes'] if optimized else [])],check=True)
    print('Runtime input', PIN, 'unmodified', flush=True)
    if not runtime_only:
        print('Optimizer', 'temporary type correction' if bridge else 'unmodified', flush=True)


if __name__ == '__main__':
    import sys
    libraries('--bridge' in sys.argv, '--release' in sys.argv, '--runtime-only' in sys.argv)
