# 로컬 AI 평가 준비 (114)

2026-09-20. **모델 미채택·추론 미구현**. 평가기 테스트 성공을 AI 품질로 해석하지 않는다.

## 첫 평가 계약

튜닝에 사용하지 않은 원본20개 이상을 평가한다. 원본 SHA256은 튜닝/평가 간 중복을
거부한다. 피사체/하늘, 머리카락/나뭇가지, 역광/반사/저대비, 해당 영역이 없는 사진을
포함해야 한다. 대표성과 수동 정답은 오너가 확인한다. 자동 생성 fixture는 실제 평가 표본이 아니다.

초기 기술 문턱은 각 사진 IoU≥0.90·1px 경계F1≥0.85·추론≤2000ms·피크≤1024MiB·
수동 대비 보조 수정 시간≤0.75다. 512×512 이하 이진 마스크로 비교하고 사진별 실패를
평균으로 감추지 않는다. 이 수치는 합의된 사용자 품질이 아니라 첫 후보를 거르는 개발 기준이다.
측정은 모델/가중치 해시·런타임 버전/피처·장치·입력 크기·콜드/웜을 함께 기록해야 한다.
평가기 자체는 그 외부 측정치의 진실성이나 모델 실행을 증명하지 않는다.

`scripts/evaluate-local-ai.py`는 P5 PGM 정답/후보 마스크를 로컬에서 비교한다. 입력은64KiB,
최대100사진·512²/사진이다. 출력은 파일 해시·사진별 지표·기술 문턱과 별도의 오너 미승인을
표시한다. 수정 시간/메모리 NaN, 차원 불일치, 경로 이탈, 표본 누수를 거부한다.
두 단위 검사는1/3 IoU·빈 마스크·작은 표본·누수/상한을 독립 기준으로 확인했다.

Windows PowerShell 개발 평가 예:

```powershell
python scripts/evaluate-local-ai.py .\local-evaluation\dataset.json |
  Out-File -Encoding utf8 .\local-evaluation\result.json
```

`dataset.json` 예(실제 판정을 위해20개 이상과 위 어려운 표본을 채운다):

```json
{"schema":1,"tuning_source_sha256":[],"cases":[{"source_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","truth":"truth.pgm","prediction":"prediction.pgm","inference_ms":100,"peak_mib":100,"manual_seconds":10,"assisted_seconds":5}]}
```

PGM은 `P5\n가로 세로\n255\n` 뒤 정확히 가로×세로 바이트를 사용한다. 128 이상이 선택이다.
예시 SHA/측정은 설명용이며 실제 품질 근거가 아니다.

## 후보 및 채택 제한

[ONNX Runtime](https://onnxruntime.ai/docs/)과 [CPU 스레드 관리](https://onnxruntime.ai/docs/performance/tune-performance/threading.html)를
조사했다. 런타임의 [MIT 라이선스](https://github.com/Microsoft/onnxruntime/blob/main/LICENSE)는
개별 모델 가중치의 재배포 조건을 대신하지 않는다. 실제 모델/가중치를 선정하거나 설치하지 않았다.

현재112의4×16선분은 임의의 피사체/하늘 세그먼트 경계를 손실 없이 담는 형식이 아니다.
이를 억지로 선분으로 근사해 AI 마스크라고 제공하지 않는다. 래스터/폴리곤의 용량·해시·
부속 복구·수동 수정 계약과109의 전체 자원 예약을 먼저 확장해야 한다. 실제 평가 사진/
수동 정답·수정 시간도 오너72 대기다. 따라서 C~F의 추론/제안 UI/실사용 판정은 미완료다.
