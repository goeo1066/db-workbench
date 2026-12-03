#!/usr/bin/env python3
"""Check SID and service-name profiles against a disposable Oracle Free database."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile
import time
from prepare_jdbc_dependencies import ORACLE, fetch

ROOT = Path(__file__).resolve().parents[1]


def wait_for_oracle(name):
    deadline = time.monotonic() + 600
    while time.monotonic() < deadline:
        status = subprocess.check_output(
            ["docker", "inspect", "-f", "{{.State.Health.Status}}", name], text=True
        ).strip()
        if status == "healthy":
            return
        time.sleep(5)
    raise RuntimeError("Disposable Oracle did not become healthy")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--library-repo", type=Path, required=True)
    library = parser.parse_args().library_repo.resolve()
    sys.path.insert(0, str(library / "scripts"))
    from check_oracle_free import IMAGE, DIGEST, build_client_runtime

    password = "SidAa3" + secrets.token_hex(18)
    env = dict(os.environ, ORACLE_PWD=password)
    if os.environ.get("GITHUB_ACTIONS") == "true":
        print(f"::add-mask::{password}", flush=True)
    name = "workbench-sid-" + secrets.token_hex(8)
    with tempfile.TemporaryDirectory(prefix="oracle-sid-") as directory:
        java = build_client_runtime(env["JAVA_HOME"], directory)
        jar = Path(directory) / "ojdbc17.jar"
        verified = fetch(ORACLE, library / "target/drivers" / Path(ORACLE[0]).name)
        jar.write_bytes(verified.read_bytes())
        if hashlib.sha256(jar.read_bytes()).hexdigest() != DIGEST:
            raise ValueError("Oracle driver checksum mismatch")

        subprocess.run(["docker", "pull", IMAGE], check=True, timeout=600)
        try:
            subprocess.run(
                ["docker", "run", "-d", "--name", name, "-p", "127.0.0.1::1521",
                 "-e", "ORACLE_PWD", IMAGE],
                env=env, check=True, timeout=60,
            )
            wait_for_oracle(name)
            sql = f"""whenever sqlerror exit failure
create user C##JDBC_SID identified by "{password}" container=all;
grant create session to C##JDBC_SID container=all;
alter session set container=FREEPDB1;
create or replace procedure C##JDBC_SID.worksheet_cursors(a out sys_refcursor, b out sys_refcursor) as
begin
  open a for select level as id from dual connect by level <= 3 order by id;
  open b for select 'cursor' as label from dual;
end;
/
declare
  fixture_tablespace varchar2(128);
begin
  select default_tablespace into fixture_tablespace from dba_users where username = 'C##JDBC_SID';
  execute immediate 'alter user C##JDBC_SID quota 10M on ' || dbms_assert.enquote_name(fixture_tablespace);
end;
/
create table C##JDBC_SID.worksheet_cell(a NUMBER(10,0), b NUMBER(10,0), note VARCHAR2(200 CHAR), amount NUMBER(10,2), primary key(a,b));
insert into C##JDBC_SID.worksheet_cell values(1,1,'old',1.25);
insert into C##JDBC_SID.worksheet_cell values(1,2,NULL,2.50);
commit;
select instance_name from v$instance;
select banner_full from v$version;
exit
"""
            setup = subprocess.run(
                ["docker", "exec", "-i", name, "sqlplus", "-s", "/ as sysdba"],
                input=sql, text=True, capture_output=True, timeout=60,
            )
            print(setup.stdout.replace(password, "[redacted]"))
            setup.check_returncode()

            binding = subprocess.check_output(["docker", "port", name, "1521/tcp"], text=True)
            env.update(
                ORACLE_SID_TEST_PORT=binding.strip().rsplit(":", 1)[1],
                ORACLE_SID_TEST_PASSWORD=password,
                JDBC_TEST_ORACLE_JAR=str(jar),
                JDBC_TEST_JAVA=str(java),
                JDBC_TEST_WORKER=str(library / "target/worker/jdbc-worker.jar"),
            )
            subprocess.run(
                ["cargo", "test", "--locked", "-p", "db-core", "--test", "oracle_sid",
                 "--", "--ignored", "--nocapture", "--test-threads=1"],
                cwd=ROOT, env=env, check=True, timeout=600,
            )
            report = {
                "source_commit": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
                "library_commit": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=library, text=True).strip(),
                "image": IMAGE,
                "driver_sha256": DIGEST,
                "runtime": "product-module-list jlink JRE",
                "sid": "FREE",
                "sid_container": "CDB$ROOT",
                "service": "FREEPDB1",
                "service_container": "FREEPDB1",
                "invalid_sid_and_service_as_sid": "ORA-12505",
                "profile_generated_urls": "pass",
                "jdbc_select_instance_container_one": "pass",
                "worksheet_terminator_literal_comment_bind_rejection_reuse": "pass",
                "table_cell_composite_key_unicode_decimal_conflict_manual_commit": "pass",
                "host": "Linux x86_64",
                "run_id": os.environ.get("GITHUB_RUN_ID"),
            }
            destination = ROOT / "target/platform-evidence/oracle-sid.json"
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_text(json.dumps(report, indent=2) + "\n")
        finally:
            subprocess.run(
                ["docker", "rm", "-f", name], stdout=subprocess.DEVNULL, check=False, timeout=60,
            )


if __name__ == "__main__":
    main()
