# 서명된 업데이트의 개발 검증

후속 브랜치 `followup/roadmap-108-116` 전용 시제품이다. **현재 검증기는 `catalog_schema == 7`만 허용한다.**
현재 후속 DB v9의 업데이트 경로로 사용할 수 없으며, v9 패키지를 통과시키려고 manifest에 7을 적어서는 안 된다.
DB 호환 정책·검증기 확장은 [남은 계획 C](../roadmaps/roadmap_121.md)에 남긴다.

[개발용 독립 설치 EXE 빌더](development-installer.md)를 추가했다. 실제 Windows 설치는 미판정이다. 기존104의 Windows 패키지와 정책/키 선택은 오너70에 남아 있다.
개발 도구는 Python3.11+와 OpenSSL이 있는 환경에서만 실행한다. CI는 사용하지 않는다.

Windows PowerShell에서 격리된 시험 파일로 검증:

```powershell
python -m unittest discover -s scripts/tests -p test_signed_update.py
python scripts/signed-update.py `
  --archive .\fixtures\package.zip `
  --manifest .\fixtures\update.json `
  --signature .\fixtures\update.sig `
  --public-key .\trusted\publisher.pem `
  --key-sha256 '<별도로 확인한 공개키 PEM의 SHA256>' `
  --versions .\test-install\versions
```

실제 업데이트 manifest 스키마는 `scripts/tests/test_signed_update.py`의 fixture가 예시다.
DB v7인 과거 시험 패키지 또는 fixture의 실제 commit/크기/SHA256을 넣고 development 채널,
sequence, `catalog_schema: 7`, 키 ID, 90일 이하 만료를 서명한다. 공개키와 pin은 패키지 밖 신뢰된 경로에서 받는다.
테스트 키를 실배포 키로 사용하지 않는다.

성공은 새 commit 폴더의 staging만 의미한다. 앱을 자동 실행/교체하지 않고 DB를 변경하지 않는다.
중단 뒤 `.update.lock` 또는 새 폴더만 남으면 다른 실행이 없는지와 서명/파일 해시를 확인한 뒤
별도로 복구한다. 자동 잠금 해제나 고아 폴더 삭제 기능은 없다. 기존 버전은 보존된다.

[계약/잔여](../adr/ADR-0104-개발-채널-서명-검증과-격리-업데이트-준비.md).
Windows 실제 설치/NTFS 잠금/권한/프로세스 종료/앱+DB 복귀는 아직 검증되지 않았다.
