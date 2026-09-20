#!/usr/bin/env python3
"""로컬 AI 후보의 고정 평가 출력/수동 정답을 비교한다. 추론이나 제품 채택을 수행하지 않는다."""
import argparse
import hashlib
import json
import math
import pathlib

PIXELS = 512 * 512


def pgm(path):
    """512² 이하의 이진 P5 마스크를 읽는다. 숨은 이미지 디코더/네트워크 의존성이 없다."""
    with path.open('rb') as stream:
        data = stream.read(PIXELS + 257)
    if len(data) > PIXELS + 256:
        raise ValueError('mask exceeds budget')
    parts = data.split(b'\n', 3)
    if len(parts) != 4 or parts[0] != b'P5' or parts[2] != b'255':
        raise ValueError('expected canonical P5: magic, dimensions, 255, pixels')
    width, height = map(int, parts[1].split())
    if width < 1 or height < 1 or width > 512 or height > 512 or len(parts[3]) != width * height:
        raise ValueError('invalid mask dimensions')
    return width, height, [value >= 128 for value in parts[3]], hashlib.sha256(data).hexdigest()


def edges(mask, width, height):
    """4방향 이웃의 선택 차이를 경계로 표시한다. 영상 가장자리는 외부0으로 본다."""
    result = set()
    for y in range(height):
        for x in range(width):
            i = y * width + x
            if mask[i] and any(nx < 0 or ny < 0 or nx >= width or ny >= height or not mask[ny * width + nx]
                               for nx, ny in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]):
                result.add((x, y))
    return result


def metrics(truth, prediction, width, height):
    """IoU와 1픽셀 허용 경계 F1을 별개로 계산한다. 두 빈 마스크는 완전 일치다."""
    if len(truth) != width * height or len(prediction) != len(truth):
        raise ValueError('mask shape mismatch')
    union = sum(a or b for a, b in zip(truth, prediction))
    iou = sum(a and b for a, b in zip(truth, prediction)) / union if union else 1.0
    a, b = edges(truth, width, height), edges(prediction, width, height)
    if not a and not b:
        return iou, 1.0
    if not a or not b:
        return iou, 0.0
    # 고정 반경으로 계산량은 이미지 면적에 비례한다.
    expanded_a = {(x + dx, y + dy) for x, y in a for dx in [-1, 0, 1] for dy in [-1, 0, 1]}
    expanded_b = {(x + dx, y + dy) for x, y in b for dx in [-1, 0, 1] for dy in [-1, 0, 1]}
    recall = len(a & expanded_b) / len(a)
    precision = len(b & expanded_a) / len(b)
    return iou, 2 * recall * precision / (recall + precision) if recall + precision else 0.0


def evaluate(document, directory):
    """튜닝/평가 원본 분리와 품질/지연/메모리/수정 시간 기준을 모두 대조한다."""
    if not isinstance(document, dict) or type(document.get('schema')) is not int or document.get('schema') != 1 or not isinstance(document.get('cases'), list) or not 1 <= len(document['cases']) <= 100:
        raise ValueError('expected 1..100 evaluation cases')
    training = set(document.get('tuning_source_sha256', []))
    seen = set()
    results = []
    for case in document['cases']:
        source = case['source_sha256']
        if not isinstance(source, str) or len(source) != 64 or any(c not in '0123456789abcdef' for c in source) or source in training or source in seen:
            raise ValueError('invalid/duplicate/leaked evaluation source')
        seen.add(source)
        paths = []
        for key in ['truth', 'prediction']:
            relative = pathlib.PurePosixPath(case[key])
            if relative.is_absolute() or '..' in relative.parts or '\\' in case[key]:
                raise ValueError('unsafe evaluation path')
            path = directory / relative
            if path.is_symlink() or not path.resolve().is_relative_to(directory.resolve()):
                raise ValueError('evaluation path escapes dataset')
            paths.append(path)
        w, h, truth, truth_hash = pgm(paths[0])
        pw, ph, prediction, prediction_hash = pgm(paths[1])
        if (w, h) != (pw, ph):
            raise ValueError('mask dimensions differ')
        iou, f1 = metrics(truth, prediction, w, h)
        for key in ['inference_ms', 'peak_mib', 'manual_seconds', 'assisted_seconds']:
            value = case[key]
            if type(value) not in [float, int] or not math.isfinite(value) or value < 0:
                raise ValueError('invalid measurement')
        if case['manual_seconds'] <= 0:
            raise ValueError('manual baseline missing')
        ratio = case['assisted_seconds'] / case['manual_seconds']
        passed = iou >= 0.90 and f1 >= 0.85 and case['inference_ms'] <= 2000 and case['peak_mib'] <= 1024 and ratio <= 0.75
        results.append({'source_sha256': source, 'iou': iou, 'boundary_f1': f1, 'assisted_ratio': ratio,
                        'passed': passed, 'truth_sha256': truth_hash,
                        'prediction_sha256': prediction_hash})
    return {'schema': 1, 'cases': results, 'technical_gate': len(results) >= 20 and all(r['passed'] for r in results),
            'owner_quality_approval': False, 'model_adopted': False}


def main():
    """로컬 평가 파일만 읽고 결과를 stdout에 출력한다. 원본 사진이나 모델을 전송하지 않는다."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('dataset', type=pathlib.Path)
    args = parser.parse_args()
    with args.dataset.open('rb') as stream:
        data = stream.read(64 * 1024 + 1)
    if len(data) > 64 * 1024:
        raise ValueError('dataset manifest exceeds 64KiB')
    print(json.dumps(evaluate(json.loads(data), args.dataset.parent), ensure_ascii=False, indent=2))


if __name__ == '__main__':
    main()
