#!/usr/bin/env python3
"""출시 근거를 검증하고 미판정·차단 항목을 출력한다. 자동 승인/전송하지 않는다."""
import argparse
import datetime
import json
import pathlib
import re

REQUIRED = {*(f'F{i}' for i in range(1, 11)), *(f'O4-{i}' for i in range(1, 6)),
            *(f'O5-{i}' for i in range(1, 5)), *(f'O6-{i}' for i in range(1, 4)), 'C1', 'E2c', 'notices', 'source', 'legal', 'support', 'branding'}
SCENARIOS = {
    'W1': {'startup', 'import-select', 'edit-export-restart', 'new-user'},
    'W2': {'hashes', 'photo-isolation', 'save-failure', 'interruption-pending',
           'external-xmp-lock', 'partial-cancel', 'relink', 'backup-bundle'},
    'W3': {'presets-copy', 'curve-replay', 'lens-denoise-sharpen', 'comparison-history',
           'current-export', 'undo-redo-restart', 'jpeg-png-tiff', 'conflict-cancel-retry'},
    'W4': {'dpi-sizes', 'ime-paths', 'keyboard-focus', 'clipboard'},
    'W5': {'catalog-mixed', 'cache-first-display', 'input-frame-query', 'resources-30min',
           'engine', 'chart-e2c', 'photo-quality'},
    'W6': {'package-identity', 'notices-sources-dxc', 'fresh-install', 'update-rollback', 'policies'},
}


def validate_paths(paths, root):
    """각 근거가 저장소 안의 실제 파일인지 확인해 끊어진 결함 기록도 거부한다."""
    if not isinstance(paths, list) or not paths:
        raise ValueError('evidence must be a nonempty path list')
    for path in paths:
        if not isinstance(path, str) or not path.split('#')[0]:
            raise ValueError('evidence path must be a nonempty string')
        candidate = (root / path.split('#')[0]).resolve()
        if not candidate.is_relative_to(root.resolve()) or not candidate.is_file():
            raise ValueError(f'missing/outside evidence: {path}')


def validate_release(data, root):
    """후보·W1~W6·잔여 결함 수용·오너 결정을 대조한다. 기록의 사실성은 수동 검토 대상이다."""
    release = data['release']
    candidate = release['candidate']
    commit, binary = candidate['commit'], candidate['executable_sha256']
    blockers = []
    if commit is None and binary is None:
        blockers.append('candidate')
    elif not (isinstance(commit, str) and re.fullmatch('[a-f0-9]{40}', commit)
              and isinstance(binary, str) and re.fullmatch('[a-f0-9]{64}', binary)):
        raise ValueError('candidate needs full source commit and executable SHA256 together')
    validate_paths(release['support_evidence'], root)
    validate_paths(release['coverage_evidence'], root)
    seen = set()
    for scenario in release['scenarios']:
        key = scenario['id']
        if key not in SCENARIOS or key in seen:
            raise ValueError('duplicate/unknown scenario')
        seen.add(key)
        if scenario['status'] not in {'pending', 'partial', 'passed', 'blocked'}:
            raise ValueError('invalid scenario status')
        validate_paths(scenario['evidence'], root)
        coverage = scenario['coverage']
        if not isinstance(coverage, list) or len(set(coverage)) != len(coverage) or not set(coverage) <= SCENARIOS[key]:
            raise ValueError('invalid scenario coverage: ' + key)
        if scenario['status'] != 'passed':
            blockers.append(key)
            continue
        if set(coverage) != SCENARIOS[key]:
            raise ValueError('incomplete passed scenario: ' + key)
        if not commit or scenario.get('commit') != commit or scenario.get('executable_sha256') != binary:
            raise ValueError('scenario does not match candidate: ' + key)
        if scenario.get('platform') != 'windows':
            raise ValueError('scenario needs Windows observation: ' + key)
        require_observation(scenario)
        if not all(scenario.get(field) for field in ('os', 'gpu', 'backend', 'driver', 'dpi', 'data_cache')):
            raise ValueError('scenario needs Windows environment: ' + key)
    if seen != set(SCENARIOS):
        raise ValueError('missing W1-W6 scenarios')
    for gate in data['gates']:
        if gate['status'] == 'passed' and (
            not commit or not commit.startswith(gate['commit'])
        ) and not (commit and gate.get('reviewed_for') == commit and gate.get('reuse_reason')):
            blockers.append('candidate-review:' + gate['id'])
    for defect in data['defects']:
        if defect['status'] == 'verified-windows':
            require_observation(defect)
            if not commit or defect.get('commit') != commit or defect.get('executable_sha256') != binary:
                blockers.append('candidate-review:' + defect['id'])
        elif defect['priority'] in {'P2', 'P3'}:
            acceptance = defect.get('acceptance')
            if not acceptance:
                blockers.append('acceptance:' + defect['id'])
                continue
            if not all(acceptance.get(field) for field in ('decision_by', 'date', 'workaround', 'support_scope')):
                raise ValueError('incomplete defect acceptance')
            datetime.date.fromisoformat(acceptance['date'])
            validate_paths(acceptance['disclosure'], root)
            validate_paths(acceptance['evidence'], root)
            if not commit or acceptance.get('commit') != commit:
                blockers.append('acceptance:' + defect['id'])
    decision = release['decision']
    if decision['status'] not in {'pending', 'no-go', 'go'}:
        raise ValueError('invalid owner decision')
    validate_paths(decision['evidence'], root)
    if decision['status'] == 'go':
        if not all(decision.get(field) for field in ('decision_by', 'date', 'scope')):
            raise ValueError('Go needs owner, date and distribution scope')
        datetime.date.fromisoformat(decision['date'])
        if not commit or decision.get('commit') != commit or decision.get('executable_sha256') != binary:
            raise ValueError('Go does not match candidate')
    else:
        blockers.append('owner-decision')
    return blockers


def require_observation(record):
    """실측 재현 단계·기대/실제·날짜를 요구해 상태만의 승격을 막는다."""
    if not all(record.get(field) for field in ('steps', 'expected', 'actual', 'date')):
        raise ValueError('observation needs steps, expected/actual and date')
    datetime.date.fromisoformat(record['date'])


def validate(data, root):
    """누락·중복·잘못된 통과 근거를 거부하며 Windows/외부 결정을 Linux로 대체하지 않는다."""
    if data.get('schema') not in {1, 2}:
        raise ValueError('unsupported release evidence schema')
    seen = set()
    for gate in data['gates']:
        key = gate['id']
        if key in seen or key not in REQUIRED:
            raise ValueError(f'duplicate/unknown gate: {key}')
        seen.add(key)
        if gate['status'] not in {'pending', 'partial', 'passed', 'blocked'}:
            raise ValueError(f'invalid status: {key}')
        expected = 'windows' if key.startswith(('F', 'O')) or key == 'C1' else 'owner'
        if gate['platform'] != expected:
            raise ValueError(f'wrong evidence platform: {key}')
        if not gate.get('note') or not gate.get('evidence'):
            raise ValueError(f'missing rationale/evidence: {key}')
        validate_paths(gate['evidence'], root)
        if gate['status'] == 'passed':
            if not re.fullmatch(r'[a-f0-9]{7,40}', gate.get('commit', '')) or not gate.get('date'):
                raise ValueError(f'pass needs tested commit and date: {key}')
            if not gate.get('steps') or not gate.get('expected') or not gate.get('actual'):
                raise ValueError(f'pass needs steps and expected/actual result: {key}')
            if expected == 'windows' and not all(gate.get(field) for field in ('os', 'gpu', 'backend', 'driver', 'dpi', 'data_cache')):
                raise ValueError(f'pass needs Windows environment: {key}')
            if expected == 'owner' and not gate.get('decision_by'):
                raise ValueError(f'pass needs owner decision: {key}')
    if seen != REQUIRED:
        raise ValueError(f'missing gates: {sorted(REQUIRED - seen)}')
    defects = set()
    for defect in data['defects']:
        if defect['id'] in defects or defect['priority'] not in {'P0', 'P1', 'P2', 'P3'}:
            raise ValueError('invalid defect ID/priority')
        defects.add(defect['id'])
        if defect['status'] not in {'open', 'deferred', 'fixed-linux', 'verified-windows'}:
            raise ValueError('invalid defect status')
        if not all(defect.get(field) for field in ('trigger', 'impact', 'evidence', 'next')):
            raise ValueError('defect needs trigger/impact/evidence/next')
        validate_paths(defect['evidence'], root)
    blockers = [gate['id'] for gate in data['gates'] if gate['status'] != 'passed'] + [
        defect['id'] for defect in data['defects']
        if defect['priority'] in {'P0', 'P1'} and defect['status'] != 'verified-windows']
    return blockers + (validate_release(data, root) if data['schema'] == 2 else ['v1-evidence'])


def main():
    """형식 오류는 1, 출시 미준비는 2, 모든 기록 조건 충족은 0으로 구분한다."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--evidence', default='docs/validation/release-results.json')
    parser.add_argument('--validate-only', action='store_true')
    args = parser.parse_args()
    root = pathlib.Path(__file__).resolve().parents[1]
    try:
        data = json.loads(pathlib.Path(args.evidence).read_text(encoding='utf-8-sig'))
        blockers = validate(data, root)
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
        parser.exit(1, f'invalid evidence: {error}\n')
    print(json.dumps({'schema': 2, 'records_valid': True, 'ready': not blockers,
                      'unresolved': blockers, 'note': 'Decision support only; no publishing or approval.'}, indent=2))
    return 0 if args.validate_only or not blockers else 2


if __name__ == '__main__':
    raise SystemExit(main())
