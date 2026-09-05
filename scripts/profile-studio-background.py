#!/usr/bin/env python3
"""Linux에서 studio의 동시 GPU 회귀 한 건을 실행하고 프로세스 RSS/관측 GPU 메모리를 기록한다."""
import argparse
import json
import os
import shutil
import subprocess
import sys
import time


def main():
    """cargo JSON 산출물의 studio 테스트 실행파일만 선택하고 현재 PID의 GPU 자료를 수집한다."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("artifacts", help="cargo test -p studio --release --features libraw --no-run --message-format=json 출력 파일")
    parser.add_argument("--backend", default="vulkan")
    args = parser.parse_args()
    if not sys.platform.startswith("linux") or not shutil.which("nvidia-smi"):
        parser.error("Linux와 nvidia-smi가 필요합니다. Windows 오너 실측 도구가 아닙니다.")
    import resource
    executable = None
    with open(args.artifacts, encoding="utf-8") as stream:
        for line in stream:
            item = json.loads(line)
            if item.get("reason") == "compiler-artifact" and item.get("target", {}).get("name") == "studio" and item.get("profile", {}).get("test"):
                executable = item.get("executable") or executable
    if executable is None:
        parser.error("studio 테스트 실행파일을 찾지 못했습니다.")
    env = os.environ.copy()
    env.update(PHOTO_REQUIRE_GPU="1", WGPU_BACKEND=args.backend)
    # 자식 테스트 출력은 터미널에 그대로 남겨 실제 백엔드·치수·표본 수와 함께 해석한다.
    process = subprocess.Popen([executable, "--exact", "background_tests::background_sensor_thumbnail_while_developing", "--nocapture"], env=env)
    peak_gpu = None
    samples = 0
    started = time.monotonic()
    try:
        while process.poll() is None:
            result = subprocess.run(["nvidia-smi", "--query-compute-apps=pid,used_gpu_memory", "--format=csv,noheader,nounits"], capture_output=True, text=True, timeout=5)
            for line in result.stdout.splitlines():
                parts = [part.strip() for part in line.split(",")]
                if len(parts) == 2 and parts[0] == str(process.pid) and parts[1].isdigit():
                    peak_gpu = max(peak_gpu or 0, int(parts[1]))
                    samples += 1
            time.sleep(0.1)
    finally:
        # 진단 도구 오류/중단 때 이 스크립트가 시작한 테스트를 고아 프로세스로 남기지 않는다.
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
    print(json.dumps({
        "exit": process.returncode,
        "elapsed_seconds": round(time.monotonic() - started, 3),
        "child_rss_peak_MiB": resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss / 1024,
        "process_gpu_observed_peak_MiB": peak_gpu,
        "gpu_samples": samples,
        "sampling": "100ms sleep plus nvidia-smi duration; observed GPU peak is a lower bound",
        "rss_scope": "maximum child RSS; includes test and small nvidia-smi child processes",
    }, indent=2))
    return process.returncode


if __name__ == "__main__":
    sys.exit(main())
