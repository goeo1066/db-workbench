#!/usr/bin/env python3
"""Downstream check invoked while jdbc-for-rust's isolated TLS database is alive."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
from package_app import package
from verify_app import verify

ROOT=Path(__file__).resolve().parents[1]

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--library-repo',type=Path,required=True)
    a=p.parse_args()
    library=a.library_repo.resolve()
    sys.path.insert(0,str(library/'scripts'))
    from package_runtime import host_target,safe_extract
    subprocess.run(['cargo','test','--locked','--workspace','--all-targets','--','--include-ignored'],cwd=ROOT,check=True)
    subprocess.run(['cargo','build','--locked','--release','-p','db-gpui'],cwd=ROOT,check=True)
    suffix='.exe' if os.name=='nt' else ''
    target=host_target()
    app=package(ROOT/'target'/'release'/f'db-workbench{suffix}',library/'target'/'packages'/target,ROOT/'target'/'packages'/target)
    archive=shutil.make_archive(str(app.parent/f'db-workbench-{target}'),'zip',app.parent,app.name)
    with tempfile.TemporaryDirectory(prefix='workbench-unpacked-') as unpacked:
        safe_extract(archive,unpacked)
        report=verify(Path(unpacked)/app.name,library)
    report['archive_extract']='pass'
    report_path=ROOT/'target'/'platform-evidence'/f'{target}.json'
    report_path.parent.mkdir(parents=True,exist_ok=True)
    report_path.write_text(json.dumps(report,indent=2)+'\n')
    print(json.dumps(report,indent=2))
