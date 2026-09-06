"""실제 판정표의 누락·근거 없는 통과·플랫폼 혼동을 방지한다."""
import copy
import importlib.util
import json
import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location('readiness', ROOT / 'scripts/release-readiness.py')
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


class ReadinessTests(unittest.TestCase):
    """오너 결과의 부재를 통과로 바꾸지 않는 검사."""
    def setUp(self):
        """공유 문서를 수정하지 않도록 각 검사마다 독립 자료를 읽는다."""
        self.data = json.loads((ROOT / 'docs/validation/release-results.json').read_text(encoding='utf-8'))

    def test_current_state_is_valid_but_not_ready(self):
        """현재 판정은 유효하지만 출시 준비 완료가 아니다."""
        self.assertIn('O5-1', MODULE.validate(self.data, ROOT))

    def test_missing_duplicate_and_cross_platform_fail(self):
        """항목 누락·중복과 Linux를 Windows 근거로 넣는 일을 거부한다."""
        for change in ('missing', 'duplicate', 'platform'):
            data = copy.deepcopy(self.data)
            if change == 'missing': data['gates'].pop()
            elif change == 'duplicate': data['gates'].append(data['gates'][0])
            else: data['gates'][0]['platform'] = 'linux'
            with self.assertRaises(ValueError): MODULE.validate(data, ROOT)

    def test_pass_needs_reproduction_and_environment(self):
        """단순 상태 변경이나 커밋만으로 Windows 통과가 되지 않는다."""
        gate = self.data['gates'][0]
        gate.update(status='passed', commit='092d8d7', date='2026-09-06')
        with self.assertRaises(ValueError): MODULE.validate(self.data, ROOT)
        gate.update(steps='fixture steps', expected='fixture expectation', actual='fixture result',
                    os='Windows test fixture', gpu='fixture', backend='dx12', driver='fixture', dpi='100%', data_cache='fixture')
        self.assertNotIn(gate['id'], MODULE.validate(self.data, ROOT))

    def test_missing_evidence_and_p1_block(self):
        """깨진 근거 링크는 오류이며 Windows 미확인 P1은 출시 차단이다."""
        self.data['defects'][0].update(priority='P1', status='fixed-linux')
        self.assertIn('SONY-BRIGHT', MODULE.validate(self.data, ROOT))
        self.data['gates'][0]['evidence'] = ['missing-file.md']
        with self.assertRaises(ValueError): MODULE.validate(self.data, ROOT)

    def test_new_windows_gates_and_broken_defect_evidence(self):
        """06 설치/복귀/축소 실기는 별도 미판정이며 결함의 깨진 근거도 거부한다."""
        pending = MODULE.validate(self.data, ROOT)
        self.assertTrue({'O6-1','O6-2','O6-3'} <= set(pending))
        self.data['defects'][0]['evidence'] = ['missing-defect-evidence.md']
        with self.assertRaises(ValueError): MODULE.validate(self.data, ROOT)


if __name__ == '__main__':
    unittest.main()
