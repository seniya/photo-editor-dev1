"""AI 평가의 참조 수치·누수·상한을 검증하며 모델 품질로 확대하지 않는다."""
import hashlib
import pathlib
import runpy
import tempfile
import unittest
from unittest.mock import patch

MODULE = runpy.run_path(str(pathlib.Path(__file__).parents[1] / 'evaluate-local-ai.py'))


class EvaluationTests(unittest.TestCase):
    """독립적인 작은 정답 배열로 품질 게이트를 검사한다."""

    def test_iou_boundary_and_empty_masks(self):
        """정확한 1/3 IoU와 빈 마스크의 경계 정의를 검증한다."""
        iou, f1 = MODULE['metrics']([True, True, False, False], [False, True, True, False], 2, 2)
        self.assertAlmostEqual(iou, 1 / 3)
        self.assertEqual(f1, 1.0)
        self.assertEqual(MODULE['metrics']([False] * 4, [False] * 4, 2, 2), (1.0, 1.0))
        self.assertEqual(MODULE['metrics']([True] * 4, [False] * 4, 2, 2), (0.0, 0.0))

    def test_dataset_leak_bounds_and_no_automatic_adoption(self):
        """측정 fixture가 좋아도 적은 표본/오너 미판정을 채택으로 바꾸지 않는다."""
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            (root / 'mask.pgm').write_bytes(b'P5\n2 2\n255\n' + bytes([255, 255, 0, 0]))
            case = {'source_sha256': 'a' * 64, 'truth': 'mask.pgm', 'prediction': 'mask.pgm',
                    'inference_ms': 100, 'peak_mib': 100, 'manual_seconds': 10, 'assisted_seconds': 5}
            document = {'schema': 1, 'cases': [case]}
            report = MODULE['evaluate'](document, root)
            self.assertTrue(report['cases'][0]['passed'])
            self.assertFalse(report['technical_gate'])
            self.assertFalse(report['model_adopted'])
            document['tuning_source_sha256'] = ['a' * 64]
            with self.assertRaises(ValueError):
                MODULE['evaluate'](document, root)
            document['tuning_source_sha256'] = []
            case['peak_mib'] = float('nan')
            with self.assertRaises(ValueError):
                MODULE['evaluate'](document, root)
            (root / 'bad.pgm').write_bytes(b'P5\n513 1\n255\n' + bytes(513))
            with self.assertRaises(ValueError):
                MODULE['pgm'](root / 'bad.pgm')

    def test_bounded_snapshot_hash_and_schema(self):
        """해시는 평가한 한 번의 제한 스냅숏에서 계산하며 재읽기와 bool 스키마를 거부한다."""
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            data = b'P5\n2 2\n255\n' + bytes([255, 0, 255, 0])
            (root / 'mask.pgm').write_bytes(data)
            case = {'source_sha256': 'b' * 64, 'truth': 'mask.pgm', 'prediction': 'mask.pgm',
                    'inference_ms': 0, 'peak_mib': 1, 'manual_seconds': 10, 'assisted_seconds': 0}
            document = {'schema': 1, 'cases': [case]}
            with patch.object(pathlib.Path, 'read_bytes', side_effect=AssertionError('unbounded reread')):
                report = MODULE['evaluate'](document, root)
            self.assertEqual(report['cases'][0]['truth_sha256'], hashlib.sha256(data).hexdigest())
            for bad in [[], {'schema': True, 'cases': [case]}]:
                with self.assertRaises(ValueError):
                    MODULE['evaluate'](bad, root)


if __name__ == '__main__':
    unittest.main()
