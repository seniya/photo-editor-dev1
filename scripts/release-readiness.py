#!/usr/bin/env python3
"""출시 근거를 검증하고 미판정·차단 항목을 출력한다. 자동 승인/전송하지 않는다."""
import argparse
import json
import pathlib
import re

REQUIRED = {*(f'F{i}' for i in range(1, 11)), *(f'O4-{i}' for i in range(1, 6)),
            *(f'O5-{i}' for i in range(1, 5)), *(f'O6-{i}' for i in range(1, 4)), 'C1', 'E2c', 'notices', 'source', 'legal', 'support', 'branding'}


def validate_paths(paths, root):
    """각 근거가 저장소 안의 실제 파일인지 확인해 끊어진 결함 기록도 거부한다."""
    if not isinstance(paths, list) or not paths:
        raise ValueError('evidence must be a nonempty path list')
    for path in paths:
        candidate = (root / path.split('#')[0]).resolve()
        if not candidate.is_relative_to(root.resolve()) or not candidate.is_file():
            raise ValueError(f'missing/outside evidence: {path}')


def validate(data, root):
    """누락·중복·잘못된 통과 근거를 거부하며 Windows/외부 결정을 Linux로 대체하지 않는다."""
    if data.get('schema') != 1:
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
    return [gate['id'] for gate in data['gates'] if gate['status'] != 'passed'] + [
        defect['id'] for defect in data['defects']
        if defect['priority'] in {'P0', 'P1'} and defect['status'] != 'verified-windows']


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
    except (OSError, ValueError, KeyError, TypeError) as error:
        parser.exit(1, f'invalid evidence: {error}\n')
    print(json.dumps({'schema': 1, 'records_valid': True, 'ready': not blockers,
                      'unresolved': blockers, 'note': 'Decision support only; no publishing or approval.'}, indent=2))
    return 0 if args.validate_only or not blockers else 2


if __name__ == '__main__':
    raise SystemExit(main())
