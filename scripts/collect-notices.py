#!/usr/bin/env python3
"""Cargo 타깃 의존성과 실제 빌드 기록의 고지 원문을 수집한다. 법률 승인과 구분한다."""
import argparse
import hashlib
import json
import pathlib
import shutil
import tarfile
import tempfile
import tomllib

LIBRAW_SHA = 'de86b035655accff8d4010f1a221fdf50d353cb7b1422ba26f14a0db92612cfa'
TARGET = 'x86_64-pc-windows-msvc'


def digest(path):
    """큰 소스/실행 파일도 스트리밍으로 SHA256을 계산한다."""
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def relative(value):
    """Windows에서도 절대경로·드라이브·상위 이동을 허용하지 않는다."""
    path = pathlib.PurePosixPath(value)
    if not value or '\\' in value or ':' in value or path.is_absolute() or '..' in path.parts:
        raise ValueError(f'unsafe relative path: {value}')
    return path


def resolved_ids(metadata):
    """studio에서 일반/빌드 의존성만 따라가며 dev-only 경로를 제외한다."""
    nodes = {node['id']: node for node in metadata['resolve']['nodes']}
    todo = [p['id'] for p in metadata['packages'] if p['name'] == 'studio' and p['id'] in metadata['workspace_members']]
    if len(todo) != 1:
        raise ValueError('one workspace studio package required')
    seen = set()
    while todo:
        key = todo.pop()
        if key in seen: continue
        seen.add(key)
        todo.extend(dep['pkg'] for dep in nodes[key]['deps'] if any(kind['kind'] != 'dev' for kind in dep['dep_kinds']))
    return seen


def observed_artifacts(path, target):
    """성공한 release studio 빌드만 인정하고 실제 관측 피처를 보존한다."""
    features = {}
    executable = None
    finished = False
    for line in path.read_text(encoding='utf-8-sig').splitlines():
        item = json.loads(line)
        if item.get('reason') == 'build-finished': finished = item['success']
        if item.get('reason') != 'compiler-artifact': continue
        features.setdefault(item['package_id'], set()).update(item.get('features', []))
        if item['target']['name'] == 'studio' and item.get('executable') and not item['profile']['test']:
            executable = pathlib.Path(item['executable'])
            normalized = str(executable).replace('\\', '/')
            if f'/{target}/release/' not in normalized or 'libraw' not in item['features']:
                raise ValueError('not the requested release target/LibRaw build')
    if not finished or executable is None or not executable.is_file():
        raise ValueError('successful studio executable artifact required')
    return features, executable


def notice_files(root, license_file):
    """중첩 고지와 내장 폰트 원문도 포함하되 디렉터리 이름만으로 바이너리를 복사하지 않는다."""
    found = set()
    for path in root.rglob('*'):
        if not path.is_file(): continue
        name = path.name.lower()
        if any(word in name for word in ('license', 'licence', 'copying', 'copyright', 'notice')) or name in {'ofl.txt', 'ufl.txt', 'hack-regular.txt'} or any(part.lower() in {'license', 'licenses'} for part in path.relative_to(root).parts[:-1]):
            if path.suffix.lower() not in {'.ttf', '.otf', '.png', '.jpg'}: found.add(path)
    if license_file:
        path = root / relative(license_file)
        if not path.is_file(): raise ValueError(f'missing license-file: {path}')
        found.add(path)
    return sorted(found)


def collect(metadata, repository, output, artifacts=None, target=TARGET, rust_sysroot=None):
    """고지 누락 시 완성 폴더를 공개하지 않고 파일/피처/출처별 해시 목록을 남긴다."""
    if output.exists(): raise ValueError('output directory already exists')
    locks = tomllib.loads((repository / 'Cargo.lock').read_text(encoding='utf-8-sig'))['package']
    checksums = {(p['name'], p['version'], p.get('source')): p.get('checksum') for p in locks}
    packages = {p['id']: p for p in metadata['packages']}
    selected = resolved_ids(metadata)
    observed, executable = observed_artifacts(artifacts, target) if artifacts else ({}, None)
    selected.update(observed)
    if not selected <= packages.keys(): raise ValueError('artifacts differ from Cargo metadata')
    supplements = json.loads((repository / 'docs/legal/notice-supplements.json').read_text(encoding='utf-8-sig'))
    nodes = {node['id']: node for node in metadata['resolve']['nodes']}
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='.notices-', dir=output.parent) as temporary:
        stage = pathlib.Path(temporary) / 'notices'
        stage.mkdir()
        records = []
        for key in sorted(selected, key=lambda k: (packages[k]['name'], packages[k]['version'])):
            package = packages[key]
            name = package['name'] + '@' + package['version']
            if package['source'] is None:
                if key not in metadata['workspace_members']: raise ValueError(f'unreviewed path dependency: {name}')
                continue
            root = pathlib.Path(package['manifest_path']).parent
            extra = supplements.get(name)
            files = [(path, path.relative_to(root).as_posix(), 'crate-source') for path in notice_files(root, package.get('license_file'))]
            if extra:
                vcs = json.loads((root / '.cargo_vcs_info.json').read_text(encoding='utf-8-sig'))['git']['sha1']
                if vcs != extra['vcs_commit']: raise ValueError(f'supplement source mismatch: {name}')
                for entry in extra['files']:
                    path = repository / relative(entry['path'])
                    if digest(path) != entry['sha256']: raise ValueError(f'supplement hash mismatch: {name}')
                    files.append((path, 'supplement/' + entry['path'], entry['url']))
            if not files or not (package.get('license') or package.get('license_file')):
                raise ValueError(f'missing license declaration/text: {name}')
            notices = []
            for path, rel, origin in files:
                if path.is_symlink() or not path.resolve().is_relative_to((repository if origin != 'crate-source' else root).resolve()):
                    raise ValueError(f'unsafe notice source: {path}')
                destination = stage / relative(name) / relative(rel)
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(path, destination)
                notices.append(dict(path=destination.relative_to(stage).as_posix(), sha256=digest(destination), origin=origin))
            # 원문이 소스 헤더에만 있는 bundled 코드를 위해 수령한 crate 전체도 제공한다.
            archive = root.parents[1].parent / 'cache' / root.parent.name / (package['name'] + '-' + package['version'] + '.crate')
            expected = checksums.get((package['name'], package['version'], package['source']))
            if not expected or not archive.is_file() or digest(archive) != expected:
                raise ValueError(f'missing/unverified original crate archive: {name}')
            destination = stage / 'crate-sources' / archive.name
            destination.parent.mkdir(exist_ok=True)
            shutil.copyfile(archive, destination)
            records.append(dict(archive=dict(path=destination.relative_to(stage).as_posix(), sha256=expected), name=package['name'], version=package['version'], license=package.get('license'), authors=package['authors'], repository=package['repository'], source=package['source'],
                                resolved_features=nodes.get(key, {}).get('features', []), observed_features=sorted(observed[key]) if key in observed else None, files=notices))
        runtime = []
        if rust_sysroot is not None:
            rust_docs = rust_sysroot / 'share/doc/rust'
            library_copyright = rust_docs / 'COPYRIGHT-library.html'
            if not library_copyright.is_file() or not (rust_docs / 'licenses').is_dir():
                raise ValueError('Rust library notices missing: install rust-docs for this toolchain')
            for path in [library_copyright, *sorted((rust_docs / 'licenses').rglob('*'))]:
                if not path.is_file(): continue
                destination = stage / 'rust-runtime' / path.relative_to(rust_docs)
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(path, destination)
                runtime.append(dict(path=destination.relative_to(stage).as_posix(), sha256=digest(destination)))
        if artifacts and not runtime: raise ValueError('observed package requires Rust runtime notices')
        inventory = dict(schema=1, rust_runtime=runtime, target=target, mode='observed-build-plus-resolved' if artifacts else 'resolved-plan-only',
                         cargo_lock_sha256=digest(repository / 'Cargo.lock'), executable_sha256=digest(executable) if executable else None,
                         packages=records, note='Conservative crate source notices, including build tools; not legal approval or proof of which native code was linked.')
        (stage / 'inventory.json').write_text(json.dumps(inventory, ensure_ascii=False, indent=2)+'\n', encoding='utf-8')
        output.parent.mkdir(parents=True, exist_ok=True)
        stage.rename(output)
    return inventory


def prepare_source(repository, output):
    """배포에 넣는 고정 tarball과 빌드할 LibRaw 소스를 일치시키고 수정된 재사용 소스를 거부한다."""
    archive = repository / 'vendor/build/LibRaw-0.22.2.tar.gz'
    if digest(archive) != LIBRAW_SHA: raise ValueError('LibRaw source archive hash mismatch')
    if output.exists() and not output.is_dir(): raise ValueError('source output must be a directory')
    with tarfile.open(archive) as tar:
        members = [m for m in tar.getmembers() if m.isfile()]
        for member in tar.getmembers():
            if not member.isfile() and not member.isdir(): raise ValueError('source archive contains special entry')
            relative(member.name)
        if output.exists():
            expected = set()
            for member in members:
                rel = pathlib.PurePosixPath(member.name).relative_to('LibRaw-0.22.2')
                path = output / rel
                expected.add(rel.as_posix())
                if path.is_symlink() or not path.is_file() or digest(path) != hashlib.sha256(tar.extractfile(member).read()).hexdigest():
                    raise ValueError(f'LibRaw source differs: {rel}')
            actual = {p.relative_to(output).as_posix() for p in output.rglob('*') if p.is_file()}
            if actual != expected: raise ValueError('unexpected LibRaw source files')
        else:
            output.parent.mkdir(parents=True, exist_ok=True)
            with tempfile.TemporaryDirectory(prefix='.libraw-', dir=output.parent) as temporary:
                stage = pathlib.Path(temporary) / 'source'
                stage.mkdir()
                for member in members:
                    rel = pathlib.PurePosixPath(member.name).relative_to('LibRaw-0.22.2')
                    path = stage / rel
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(tar.extractfile(member).read())
                stage.rename(output)
    return output


def main():
    """로컬 Cargo 자료만 읽어 재현 가능한 고지/소스 폴더를 생성한다."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--repository', type=pathlib.Path, default=pathlib.Path(__file__).resolve().parents[1])
    parser.add_argument('--metadata', type=pathlib.Path)
    parser.add_argument('--artifacts', type=pathlib.Path)
    parser.add_argument('--rust-sysroot', type=pathlib.Path)
    parser.add_argument('--output', type=pathlib.Path, required=True)
    parser.add_argument('--prepare-source', action='store_true')
    args = parser.parse_args()
    try:
        if args.prepare_source: print(prepare_source(args.repository, args.output))
        else:
            metadata = json.loads(args.metadata.read_text(encoding='utf-8-sig'))
            result = collect(metadata, args.repository, args.output, args.artifacts, rust_sysroot=args.rust_sysroot)
            print(f"{result['mode']}: {len(result['packages'])} third-party packages")
    except (ValueError, OSError, KeyError, TypeError) as error: parser.exit(1, f'{error}\n')


if __name__ == '__main__':
    main()
