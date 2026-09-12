#!/usr/bin/env python3
"""Compare FXC/DXC in catalog-free --gpu-check subprocesses with a bounded wait."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time


def run_check(command, environment, log, timeout):
    """Terminate only the diagnostic child on timeout and preserve its last flushed stage."""
    started = time.monotonic()
    with Path(log).open('xb') as output:
        child = subprocess.Popen(command, env=environment, stdout=output, stderr=subprocess.STDOUT,
                                 stdin=subprocess.DEVNULL)
        timed_out = False
        try:
            code = child.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            timed_out = True
            child.kill()
            code = child.wait()
        finally:
            # Interruptions also clean up only this diagnostic child.
            if child.poll() is None:
                child.kill()
                child.wait()
    return {'exit_code': code, 'timeout': timed_out, 'seconds': round(time.monotonic() - started, 3),
            'log': str(log)}


def main():
    """Force Dx12 and run identical headless checks, never launch the editing UI."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--executable', type=Path,
                        default=Path(__file__).resolve().parents[1] / 'target/release/studio.exe')
    parser.add_argument('--timeout', type=int, default=90)
    args = parser.parse_args()
    if not args.executable.is_file() or not 1 <= args.timeout <= 600:
        parser.error('studio.exe must exist and timeout must be 1..600 seconds')
    directory = Path(tempfile.mkdtemp(prefix='studio-dx12-'))
    results = {}
    for compiler in ['fxc', 'dxc']:
        environment = os.environ.copy()
        environment.update(WGPU_BACKEND='dx12', WGPU_DX12_COMPILER=compiler, RUST_BACKTRACE='1')
        print('Checking ' + compiler + '; log: ' + str(directory), flush=True)
        results[compiler] = run_check([str(args.executable.resolve()), '--gpu-check'], environment,
                                      directory / (compiler + '.log'), args.timeout)
        print(compiler + ': ' + json.dumps(results[compiler]), flush=True)
    (directory / 'summary.json').write_text(json.dumps(results, indent=2), encoding='utf-8')
    return int(any(r['timeout'] or r['exit_code'] != 0 for r in results.values()))


if __name__ == '__main__':
    raise SystemExit(main())
