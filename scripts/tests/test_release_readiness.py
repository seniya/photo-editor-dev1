"""실제 판정표의 누락·근거 없는 통과·플랫폼 혼동을 방지한다."""
import copy
import importlib.util
import json
import pathlib
import subprocess
import sys
import tempfile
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

    def ready_fixture(self):
        """실제 판정표에 쓰지 않는 완전한 가상 후보로 성공 경로와 누락 방지를 검사한다."""
        data = copy.deepcopy(self.data)
        commit, binary = 'a' * 40, 'b' * 64
        observation = dict(commit=commit, date='2026-09-19', steps='fixture steps',
                           expected='fixture expectation', actual='fixture observation')
        environment = dict(os='Windows fixture', gpu='fixture', driver='fixture',
                           backend='dx12', dpi='100%', data_cache='fixture')
        for gate in data['gates']:
            gate.update(observation, status='passed', decision_by='fixture owner', **environment)
        release = data['release']
        release['candidate'] = dict(commit=commit, executable_sha256=binary)
        for scenario in release['scenarios']:
            scenario.update(observation, status='passed', platform='windows', executable_sha256=binary,
                            coverage=sorted(MODULE.SCENARIOS[scenario['id']]), **environment)
        for defect in data['defects']:
            if defect['priority'] in {'P0', 'P1'}:
                defect.update(observation, status='verified-windows', executable_sha256=binary)
            else:
                defect['acceptance'] = dict(commit=commit, date='2026-09-19', decision_by='fixture owner',
                    workaround='fixture workaround', support_scope='fixture scope',
                    disclosure=['docs/product/v1-distribution-policy.md'], evidence=defect['evidence'])
        release['decision'].update(status='go', commit=commit, executable_sha256=binary,
                                   decision_by='fixture owner', date='2026-09-19', scope='fixture only')
        return data

    def test_complete_fixture_and_legacy_cannot_skip_v1(self):
        """후보 전체 기록은 통과하지만 구형29항목만 통과한 기록은 출시 준비가 아니다."""
        data = self.ready_fixture()
        self.assertEqual(MODULE.validate(data, ROOT), [])
        data['schema'] = 1
        del data['release']
        self.assertIn('v1-evidence', MODULE.validate(data, ROOT))

    def test_scenario_coverage_platform_candidate_and_environment(self):
        """부분 통과·Linux 대체·다른 실행본·근거 없는 Windows 판정을 거부한다."""
        for change in ('coverage', 'platform', 'commit', 'hash', 'date', 'environment', 'duplicate', 'missing'):
            data = self.ready_fixture()
            scenario = data['release']['scenarios'][0]
            if change == 'coverage': scenario['coverage'].pop()
            elif change == 'platform': scenario['platform'] = 'linux'
            elif change == 'commit': scenario['commit'] = 'c' * 40
            elif change == 'hash': scenario['executable_sha256'] = 'c' * 64
            elif change == 'date': scenario['date'] = 'not a date'
            elif change == 'environment': scenario.pop('driver')
            elif change == 'duplicate': data['release']['scenarios'].append(scenario)
            else: data['release']['scenarios'].pop()
            with self.subTest(change=change), self.assertRaises(ValueError): MODULE.validate(data, ROOT)

    def test_candidate_acceptance_and_owner_decision_block(self):
        """잔여 P2 수용·현재 후보 검토·오너 Go는 다른 항목 통과로 대체할 수 없다."""
        for change, blocker in [('acceptance', 'acceptance:SONY-BRIGHT'),
                                ('decision', 'owner-decision'), ('old-gate', 'candidate-review:F1'),
                                ('critical', 'PACKAGE-DXC')]:
            data = self.ready_fixture()
            if change == 'acceptance': data['defects'][0].pop('acceptance')
            elif change == 'decision': data['release']['decision']['status'] = 'pending'
            elif change == 'old-gate': data['gates'][0]['commit'] = 'c' * 40
            else: data['defects'][-1]['status'] = 'fixed-linux'
            self.assertIn(blocker, MODULE.validate(data, ROOT))
        data = self.ready_fixture()
        data['gates'][0].update(commit='c' * 40, reviewed_for='a' * 40, reuse_reason='fixture unchanged scope')
        self.assertEqual(MODULE.validate(data, ROOT), [])

    def test_malformed_evidence_and_unproven_go_fail(self):
        """잘못된 경로 자료와 다른 후보에 대한 출시 결정은 기록 오류다."""
        for change in ('path', 'go', 'candidate', 'acceptance'):
            data = self.ready_fixture()
            if change == 'path': data['gates'][0]['evidence'] = [None]
            elif change == 'go': data['release']['decision']['commit'] = 'c' * 40
            elif change == 'candidate': data['release']['candidate']['commit'] = 'abc1234'
            else: data['defects'][0]['acceptance'].pop('workaround')
            with self.subTest(change=change), self.assertRaises(ValueError): MODULE.validate(data, ROOT)

    def test_cli_exit_codes_and_malformed_root(self):
        """CLI는 완전한 가상 기록0·미준비2·오류1을 실제 프로세스에서 구분한다."""
        with tempfile.TemporaryDirectory() as temporary:
            path = pathlib.Path(temporary) / 'evidence.json'
            for data, args, expected in [(self.ready_fixture(), [], 0), (self.data, [], 2),
                                         (self.data, ['--validate-only'], 0), ([], [], 1)]:
                path.write_text(json.dumps(data), encoding='utf-8')
                result = subprocess.run([sys.executable, str(ROOT / 'scripts/release-readiness.py'),
                                         '--evidence', str(path), *args], capture_output=True, text=True)
                self.assertEqual(result.returncode, expected, result.stderr)


if __name__ == '__main__':
    unittest.main()
