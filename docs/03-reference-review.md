# DB Workbench — 3단계: 참고 제품 검토와 전체 정합성 재검토

## 다음 워크시트 개발판의 참조 및 정합성 검토

| 목표 | 공식 자료에서 확인한 동작 | 우리 제품의 설계 결정 |
|---|---|---|
| IDE-MC | DataGrip은 편집기 내 여러 위치에 입력·붙여넣기를 적용한다. 커서 추가는 macOS Option+Shift+Click, Windows Alt+Shift+Click이고 다음 일치 항목 추가는 각각 Ctrl+G, Alt+J다. [다중 커서](https://www.jetbrains.com/help/datagrip/multicursor.html) · [macOS 키맵](https://www.jetbrains.com/help/datagrip/reference-keymap-mac-default.html) · [Windows 키맵](https://www.jetbrains.com/help/datagrip/reference-keymap-win-default.html) | 위 두 명령을 플랫폼 기본키로 채택한다. 실제 한글 IME와 한 번의 Undo를 양 OS에서 시험한다. |
| IDE-CELL | DataGrip은 테이블의 로컬 수정을 제출할 수 있다. DBeaver는 데이터 편집과 행 식별을 다루며 실제 키가 없으면 가상 키 구성도 제공한다. [DataGrip 제출](https://www.jetbrains.com/help/datagrip/submitting-and-reverting-changes.html) · [DBeaver 데이터 편집](https://dbeaver.com/docs/dbeaver/Data-Viewing-and-Editing/) · [가상 키](https://dbeaver.com/docs/dbeaver/Virtual-Keys/) | Apply와 Commit을 나누고, 최초 편집 범위는 메타데이터에서 전체 PK가 확인된 기본 테이블로 제한한다. |
| IDE-TX | DBeaver는 Auto·Manual 모드와 명시적 Commit·Rollback을 제공한다. [DBeaver 트랜잭션 모드](https://dbeaver.com/docs/dbeaver/Auto-and-Manual-Commit-Modes/) | 수동 커밋을 기본으로 삼는 것은 우리 제품 요구다. 첫 쓰기 전 모드 확인과 미지원·불명 상태를 시험한다. |
| IDE-REF | Oracle SQL Developer 데스크톱은 워크시트의 문장 결과와 스크립트 출력을 구분한다. Postico 2는 한 쿼리 편집기에서 여러 결과를 전환해 본다. Oracle JDBC는 REF CURSOR를 결과 집합으로 읽는 경로를 설명한다. [SQL Developer 24.3](https://docs.oracle.com/en/database/oracle/sql-developer/24.3/rptug/sql-developer-concepts-usage.html) · [Postico 결과 보기](https://eggerapps.at/postico2/documentation/sql-query-view.html) · [Oracle 19c](https://docs.oracle.com/en/database/oracle/oracle-database/19/jjdbc/Oracle-extensions.html) · [Oracle 26ai](https://docs.oracle.com/en/database/oracle/oracle-database/26/jjdbc/Oracle-extensions.html) | 루틴 호출당 이름 있는 커서 탭과 스칼라 출력을 보여 준다. Oracle 동작 판정에는 각 버전의 실서버 증거가 필요하다. |

기존 목표의 일반 조회 결과는 계속 읽기 전용으로 두고, 별도 테이블 편집 화면을 IDE-CELL로 명시했다. 편집기의 다중 선택과 다중 SQL 실행도 서로 다른 요구로 정리했다. JDBC의 기존 연결 기본값을 유지하면서 워크시트만 Manual을 요구할 수 있도록 두 프로젝트의 책임을 구분했다. [워크시트 목표](01-goals-and-tests.md) · [상세 설계 및 인수 시험](WORKSHEET-EDITING-PLAN.ko.md) · [기존 알파 비교와 후속 우선순위](CLIENT-COMPARISON.ko.md)

## 초기 제품 검토

- 검토일: 2026-12-03 (Asia/Seoul)
- 순서: 01 목표·시험 작성 → 02 상세 설계 작성 → 이 문서에서 공식 자료와 원문 전항목 재비교
- 입력 문서 상태: 초기 요구사항 초안. 그 안의 제안과 현재 사용자의 직접 요청을 구별한다.
- 현재 판정: 기획 기준선 작성 완료, 메인 검토 후 구현 지시 가능. 실제 제품/플랫폼 시험은 `NOT_RUN`이며 이 문서가 구현 통과 증거는 아니다.

## 1. 조사 원칙과 참조 역할

DataGrip을 주 작업 흐름과 단축키의 기준으로 삼고, DBeaver는 JDBC 범용성과 결과/트랜잭션 제어, Oracle SQL Developer는 worksheet와 연결의 명확한 관계, Postico 2는 간결한 macOS 사용 흐름을 참고한다. 특정 제품이 객관적으로 가장 현대적이라는 평가를 검증 사실로 기록하지 않는다. 사용자의 UX 선호를 설계 우선순위로 적용한다.

공식 문서에서 확인한 동작과 이 제품에 새로 제안하는 설계를 분리했다. 화면 자산·아이콘·브랜드를 복사하지 않는다. URL은 원문 위치이며 문서 내용은 열람 시점 기준이다. 제품 기능·에디션·OS별 차이를 구별한다.

## 2. 참고점별 적용과 차이

### R-DG-01 — SQL 실행 대상과 연결 맥락

DataGrip은 쿼리 파일/콘솔에서 실행 대상을 선택하고, 선택 SQL과 연결된 데이터 소스·세션을 이용하는 작업 흐름을 제공한다. 실행할 범위가 편집기에서 드러나는 점을 참고한다. [공식 Run queries](https://www.jetbrains.com/help/datagrip/run-a-query.html)

적용: 02 §2/4의 세션 표시줄, 선택 범위 강조, 실행 당시 SQL snapshot, 연결 대상 표시. T-03/T-04/T-17로 검증한다. 차이: DB Workbench는 연결 dialect의 library guard가 단일 문장으로 확인한 범위만 실행한다. DataGrip의 여러 문장 선택/스크립트 기능을 아직 지원하는 것으로 표시하지 않는다.

### R-DG-02 — 편집기와 결과 중심 작업

DataGrip의 편집기는 SQL 작성과 실행 동작을 같은 작업 공간에 둔다. 실행/파라미터 등 도구가 편집 맥락에 연결되어 있다. [공식 Code editor](https://www.jetbrains.com/help/datagrip/code-editor.html)

적용: 연결 탐색기, SQL 탭, 결과/메시지 pane, 얇은 실행 toolbar를 기본 골격으로 삼는다. 명령 팔레트에서 같은 action을 호출한다. 02 §2/4/6, T-04/T-17. 후속: completion·formatter·explain·refactor는 별도 검증 범위로 두고 현재 toolbar에 가짜 action을 만들지 않는다.

### R-DG-03 — OS별 키맵

DataGrip은 macOS와 Windows의 기본 키맵을 따로 문서화하고 설정에서 변경할 수 있게 한다. Find Action, Find, Save, Undo/Redo, 탭 이동, Settings의 OS 차이를 참고했다. [공식 macOS keymap](https://www.jetbrains.com/help/datagrip/reference-keymap-mac-default.html), [공식 Windows keymap](https://www.jetbrains.com/help/datagrip/reference-keymap-win-default.html), [단축키 설정](https://www.jetbrains.com/help/datagrip/configuring-keyboard-and-mouse-shortcuts.html)

적용: 02 §5의 action/context/OS 기반 키맵, 중복 감지, 메뉴/툴팁 동기화. T-17. 확인 한계: 일반 IDE keymap의 VCS Commit/rollback을 DB transaction commit/rollback으로 오인하지 않는다. Cmd+Enter 실행은 이 제품의 macOS 기본값으로 채택하고 공식 문서의 표시 keymap에 따른 정확한 DB action 대응은 실기 검증에 남긴다. F6 영역 이동은 제품 자체 정책이다.

### R-DG-04 — 비밀번호 수명과 저장 위치

DataGrip의 비밀번호 설정은 OS keychain, KeePass, 저장 안 함 등 선택을 제공하며 native keychain 옵션의 OS 적용 범위가 다르다. 연결 폼에서도 비밀번호 저장 수명을 선택할 수 있고, URL에 넣은 민감 값의 평문 노출을 주의하도록 설명한다. [공식 Passwords](https://www.jetbrains.com/help/datagrip/reference-ide-settings-password-safe.html), [Data Sources and Drivers](https://www.jetbrains.com/help/datagrip/data-sources-and-drivers-dialog.html)

적용: 02 §3/10에서 비밀과 일반 설정 분리, 저장 안 함/앱 동안/OS store 정책, URL 비밀 분리·저장 차단. T-06/T-10/T-11. 차이: Windows Credential Manager는 DB Workbench의 설계 선택이며 DataGrip Windows가 그 방식을 쓴다고 주장하지 않는다. SQLite 역시 독자 설계다.

### R-DB-01 — batch fetch와 부분 결과

DBeaver는 결과 fetch size와 다음 구간 읽기를 설정하고 결과의 일부를 점진적으로 탐색하는 기능을 제공한다. [공식 Data Editor preferences](https://dbeaver.com/docs/dbeaver/Data-Editor-preferences/), [공식 Data Editor](https://dbeaver.com/docs/dbeaver/Data-Editor/)

적용: 02 §6/11의 batch size, 로드 행 수, 다음 배치, 상한·잘림 표시. T-07. 차이: DB Workbench는 MVP에서 fetch all을 기본 제공하지 않고 행/바이트 상한을 함께 적용한다. 가상화가 driver의 전체 버퍼링을 막는다고 가정하지 않는다. 서버-side ordering이나 결과 편집은 후속 범위다.

### R-DB-02 — 명시적 transaction mode

DBeaver는 Auto-commit과 Manual commit 상태를 구분하고 Commit/Rollback 및 미완료 변경 표시를 제공한다. [공식 Transaction mode](https://dbeaver.com/docs/dbeaver/Auto-and-Manual-Commit-Modes/)

적용: 02 §7/8의 상시 모드 표시, 수동 transaction 종료 선택, Unknown 상태. T-09. 차이: Smart commit이나 production 자동 정책은 초기 버전에 그대로 가져오지 않는다. SQL 첫 단어로 쓰기 여부를 판정해 임의 모드 전환하지 않는다. 환경 label은 사용자에게 정보를 주지만 DB 권한을 대체하지 않는다.

### R-DB-03 — 실행과 취소의 상세 설정

DBeaver의 SQL 실행 설정은 쿼리 timeout, 결과 fetch 및 스크립트의 transaction/error 정책을 구분한다. [공식 SQL execution](https://dbeaver.com/docs/dbeaver/SQL-Execution/)

적용: 02 §7의 연결/query/fetch timeout 구분, 취소 요청과 완료 구분. T-08. 차이: 스크립트 병렬 실행/commit 방식은 MVP에 넣지 않는다. 세션당 한 작업 정책을 유지한다. 스크립트 실행을 확장할 때는 transaction/error 정책 전체를 별도 설계한다.

### R-DB-04 — secure storage와 에디션 차이

DBeaver 공식 secure storage 문서는 여러 password provider와 에디션별 제공 범위를 구분한다. [공식 Secure storage](https://dbeaver.com/docs/dbeaver/Security/), [공식 Integrated security](https://dbeaver.com/docs/dbeaver/Integrated-Security/)

적용: 제품이 제공하는 저장 방식과 실제 OS 지원 여부를 명시하고 저장소 실패 시 평문 fallback을 하지 않는다. T-11. 차이: DBeaver의 특정 에디션 암호화 정책을 모든 버전이 공통 사용한다고 일반화하지 않는다. 이 제품은 자체 암호화 알고리즘 대신 OS credential API를 활용한다.

### R-OR-01 — worksheet와 연결, transaction 도구

Oracle SQL Developer의 SQL Worksheet는 연결을 대상으로 SQL을 작성·실행하고 관련 toolbar와 결과를 제공한다. [공식 SQL Developer 21.4 Concepts and Usage, Using the SQL Worksheet](https://docs.oracle.com/en/database/oracle/sql-developer/21.4/rptug/sql-developer-concepts-usage.html)

적용: 02 §2/4/8의 명확한 세션 표시와 commit/rollback 접근성. T-03/T-09/T-17. 차이: Oracle 전용 PL/SQL/SQL*Plus/DBA 기능은 초기 범위가 아니다. UI에 Oracle profile을 노출하더라도 실제 통합 시험 전에는 지원 완료로 표시하지 않는다. 오래된 문서의 keymap을 DataGrip 중심 키맵에 섞지 않는다.

### R-PO-01 — 적은 단계의 연결 진입과 SQL 파일 작업

Postico 2는 간결한 서버 접근, 서버 필터/그룹, 여러 SQL 파일·탭과 자동 저장 중심 작업을 소개한다. [Postico 2 공식 제품 페이지](https://eggerapps.at/postico2/), [공식 문서](https://eggerapps.at/postico2/documentation/)

적용: 02 §2/3의 프로필 검색과 기본/고급 설정 분리, 넓은 결과 영역, 파일 기반 SQL 작업. T-03/T-04/T-17. 차이: 자동 저장은 편의성 참고점이지만 이 제품의 SQL 기록과 복구 초안은 민감성 때문에 기본 off다. 사용자 지정 파일 저장은 명시 동작이다. 클라우드 동기화·서버 그룹·테이블 구조 수정·셀 수정은 별도 후속 범위다. Postico가 Mac 제품이라는 사실로 Windows UI를 자동 검증했다고 판단하지 않는다.

### R-PO-02 — OS 비밀 저장소 사용 관례

Postico의 이전 버전 보안 문서는 사용자가 선택할 때 login keychain에 비밀번호를 저장하는 방식을 설명한다. [Postico 1.5.9 Security](https://eggerapps.at/postico/docs/v1.5.9/security.html)

적용: macOS Keychain opt-in이라는 사용 관례의 참고다. 이 링크는 **Postico 2의 현재 저장 구현을 입증하는 자료가 아니다**. 최신 Postico 2의 내부 저장 포맷을 추정하지 않는다. DB Workbench의 OS store 구현은 T-11에서 직접 검증한다.

## 3. 참고점 → 목표 → 설계 → 시험 대응

| 기능/문제 | 참고점 | 목표 | 설계 | 시험 |
|---|---|---|---|---|
| 연결 대상·세션 구분 | R-DG-01, R-OR-01 | G-02 | 02 §2/3/4 | T-03/T-09/T-17 |
| SQL 실행 범위 | R-DG-01/02 | G-02/G-07 | 02 §4 | T-04 |
| 다중 탭·파일 | R-DG-02, R-PO-01 | G-07 | 02 §4/10 | T-04/T-12 |
| 키보드와 action 검색 | R-DG-03 | G-07 | 02 §5 | T-13/T-17 |
| 배치/행 제한/큰 결과 | R-DB-01 | G-03/G-04 | 02 §6/11 | T-05/T-07 |
| transaction 종료 의미 | R-DB-02, R-OR-01 | G-02 | 02 §7/8 | T-08/T-09 |
| timeout/취소 | R-DB-03 | G-04 | 02 §7 | T-08/T-16 |
| 비밀 저장/수명 | R-DG-04, R-DB-04, R-PO-02 | G-05 | 02 §3/10 | T-06/T-10/T-11 |
| 단순한 연결 UX | R-PO-01 | G-07 | 02 §2/3 | T-17 |
| 실제 JDBC/worker | 제품 요구·사용자 결정 | G-01/G-06 | 02 §1/7/12 | T-01/T-02/T-15 |
| metadata/dialect | 제품 요구 | G-02/G-03 | 02 §9 | T-14/T-19 |
| 공개 저장소/Gitflow | 사용자 직접 요청 | G-08 | 02 §12/13 | T-18 |

모든 기능에 경쟁 제품 근거를 억지로 붙이지 않는다. 프로세스 IPC, secret classification, 행/바이트 상한, exact type 보존, Gitflow는 이 제품의 요구와 아키텍처에서 도출한 설계다.

## 4. 원문 전체 및 1→2 정합성 검토

81개 원문 bullet은 01 §6에 개별 ID로 보존되어 있다. 다음 검토는 기능군만 읽고 끝낸 것이 아니라 해당 ID 범위의 모든 항목을 대상으로 수행했다. 구현 증거는 아직 없으므로 `계획 반영`은 실행 PASS를 뜻하지 않는다.

| 원문 범위 | 검토 결과 | 반영 위치/시험 | 잔여 확인 |
|---|---|---|---|
| §1 제품 방향 | 독립 제품, Rust library, UI 분리 유지 | 01 G-01~08, 02 §1 | 라이브러리 정본 계약과 맞추기 |
| §2 실행 선행 | 실제 JAR/DB/SELECT 1/정리의 P0 유지 | T-01, 02 ADR-002 | 번들 Java worker 통합 증거 |
| §3 경계 7개 | UI/Java handle 금지, IDs, 주입 시험, metadata API, 기존 정책/버전 고정 모두 반영 | REQ-3, T-02, 02 §7/9/12 | 실제 공개 API 리뷰 |
| §4 사용자 흐름 | 등록부터 종료까지 8단계 포함 | T-17, 02 §2~9 | 양 OS UI 실행 |
| §5.1 연결 9개 | CRUD/JAR/비밀/테스트/상태/격리/대상/미지원/재연결 모두 반영 | REQ-5.1, T-03/06/11, 02 §3/7 | URL secret 분류 실제 시험 |
| §5.2 편집 8개 | 다중 탭/편집/선택/단일문장/파서/실행상태/한글/닫기 모두 반영 | REQ-5.2, T-04/17, 02 §4/5 | parser의 dialect 지원, IME 수동 검증 |
| §5.3 결과 11개 | 타입/오류/응답성/batch/limit/copy/read-only/concurrency 반영 | REQ-5.3, T-05/06/07, 02 §6/7/11 | worker heap 포함 boundedness |
| §5.4 수명 8개 | timeout/취소확인/미지원/정리/해제/재사용/thread/강제종료 반영 | REQ-5.4, T-08/16, 02 §7 | cancel 독립 제어 경로 |
| §5.5 metadata 5개 | 계층/타입/PK/lazy/quote/미지원 포함 | REQ-5.5, T-14, 02 §9 | driver-specific metadata |
| §5.6 transaction 6개 | mode/commit/rollback/탭관계/종료/unknown/재실행금지 반영 | REQ-5.6, T-09, 02 §8 | commit 응답 유실 재현 |
| §5.7 저장 4개 | 일반저장/OS비밀/후속기록/로그 반영 | REQ-5.7, T-10~12, 02 §10 | 실제 OS secret API |
| §6 GPUI 6개 | IME/focus/가상화/큰셀/백그라운드/양OS 게이트 | REQ-6, T-07/13/15, 02 §11 | GPUI는 검증 전 후보 |
| §7 품질 7개 | 장애/state/호환표/검증조합/no-external-JVM/license/JAR trust | REQ-7, T-06/15/16/18, 02 §12 | package/runtime/NOTICE |
| §8 필수 시나리오 10개 | 실제 connection/type/tx/cancel/large/disconnect/leak/isolation/TLS 포함 | REQ-8, T-01/05/08/09/16 | I/E 시험 실행 |
| §9 제외 | 명시 제외 유지, Postico 기능 자동 확장 안 함 | 01 §1, 02 §1 | 후속 기능은 별도 변경 |
| §10 결정 | 이름/OS/session/worker/storage 기본 확정, UI/버전/성능은 게이트 | 02 ADR/§11/12 | 메인 contract와 실측 |

## 5. 검토에서 발견해 수정한 사항

| 결함 | 분류 | 수정 | 재검토 |
|---|---|---|---|
| 단일 문장 정책인데 parse 실패를 사용자 확인으로 우회 가능 | 기획 불합치 | T-04와 02 §4에서 PostgreSQL parser exactly-one 강제; parse 실패/여러문장 거부 | 목표→상세→참고점 다시 비교 |
| 자체 Rust runtime 상태와 제품 실행 선택 혼재 | 기획/방향 결정 | 사용자 선택대로 번들 Java worker, 자체 runtime 연구 분리 | G-01/P0/ADR-002/003/T-15 일치 |
| Gitflow branch prefix 문서 차이 | 기획 정합성 | codex/feature, codex/release, codex/hotfix로 통일 | T-18과 02 §12 일치 |
| 접근성 추가 기준을 원문 직접 요구처럼 취급할 가능성 | 요구 출처 구분 | ADD-A11Y/PERF/STORE 표기; IME/focus 원문 필수와 추가 항목 분리 | 01 §1/4, 02 §11 반영 |
| 일반 keymap의 VCS commit을 DB commit으로 오인할 가능성 | 참고 해석 | DB commit/rollback은 버튼/명령에 먼저 연결, VCS 키 자동 차용 안 함 | 02 §5 및 R-DG-03 |
| 참고 제품의 저장 내부를 추정할 가능성 | 근거 부족 | SQLite/Windows Credential Manager를 독자 설계로 명시 | R-DG-04/R-PO-02 |
| 셀 inspector가 worker max_cell 한도를 우회할 가능성 | 계약 불합치 | 1 MiB 초과 ValueTooLarge, inspector는 전달된 값만 표시 | T-07/02 §6/11 |
| 프로필 변경 후 저장 암호가 새 endpoint로 전달될 가능성 | 보안 설계 결함 | profile+connection identity에 secret 바인딩, 대상 변경 시 무효화/재입력 | T-03/T-11, ADR-013 |
| TLS 검증 강도 기본값 불명확 | 보안 설계 결함 | PostgreSQL verify-full 기본, 완화는 명시 선택 및 표시 | T-16, ADR-014 |
| 단일 문장 검증에 대한 라이브러리 책임 확대 | 아키텍처 경계 | 메인 동결 계약에 따라 library execute 진입에서 validation 강제, db-core는 같은 공개 helper 사용; 기존 연구 trait와 새 고수준 API 구분 | T-04와 02 §4/7 |

## 6. 구현 지시 전 확인 및 후속 검토

문서 순서 1→2→3은 수행했다. 구현 시작 전 메인 에이전트는 API/IPC 정본의 타입·결과·에러·취소·타임아웃과 이 기획을 대조해야 한다. GPUI 시제품의 최신 dependency/최소 OS 조사는 이 문서에 임의 확정하지 않고 실측 ADR에 기록한다. 단일 문장 parser, 값의 exact encoding, bounded frame/result, concurrent cancel, OS secret backend는 위험도가 높으므로 계약과 시험을 먼저 고정한다.

개발 산출물 검토는 01의 G/T/REQ 전체→02의 동작/상태/데이터/키맵→이 문서의 참고점/출처/정합성 순서로 진행한다. 계획 문제는 1→2→3을 수정하고 4단계 개발 지시를 다시 발행한다. 개발 문제는 요구 ID와 재현 시험을 명시해 수정 지시하고 회귀 검증한다. 환경 차단은 원인과 필요한 실행 환경을 기록하며 미실행을 PASS로 바꾸지 않는다.

현재 기획으로 보장하지 않는 것: JDBC/Oracle 호환성, Windows 실행, macOS IME, 접근성 완성, 성능 수치, runtime bundle 설치, 서명·공증. 이들은 작성된 테스트의 실제 증거로만 완료 판정한다.

## 7. 메인 승인 기록

2026-12-03: 01 전체 G/T/REQ 81항목 → 02 상세동작 → 03 공식근거 순서로 검토했다. 마지막 library SQL guard 소유권 불합치를 수정하고 재대조했다. `jdbc-for-rust/docs/API-CONTRACT.md` 9절의 동결사항과 `UI-CORE-CONTRACT.md`를 개발 경계로 적용한다. GPUI Kit 0.12.0 시제품을 먼저 실제 빌드하며 채택은 입력/그리드/양 OS 검증으로 결정한다. 단계4 개발을 시작하되 단계5 증거는 별도로 남긴다.


## 추가 요구 참고·전체 정합성 재검토 — 2026-12-03, 단계 3

Oracle 공식 [26ai JDBC 시작 안내](https://docs.oracle.com/en/database/oracle/oracle-database/26/jjdbc/JDBC-getting-started.html)는 DB/JDBC/JDK 호환성을 별도 표로 다루며 19c와 26ai 대상의 driver 호환 정보를 제공한다. 이는 driver 가능성의 근거이며 DB Workbench 자체 통합 합격의 근거가 아니다. [Thin driver 설명](https://docs.oracle.com/en/database/oracle/oracle-database/26/jjdbc/introducing-JDBC.html)의 TCP/TCPS 경로를 Oracle 연결 예제에 대응한다. T-19의 실제 인스턴스 시험은 여전히 필요하다.

pgJDBC [공식 설정 안내](https://jdbc.postgresql.org/documentation/setup/)의 JAR classpath·서버 연결 설정은 공통 등록/worker 경로의 근거다. PG 10~최신 전체 버전에 대한 제품 호환성은 이 문서에서 추정하지 않고 T-20 매트릭스로 증명한다. Xerial [공식 README](https://github.com/xerial/sqlite-jdbc/blob/master/README.adoc)는 주요 OS native library를 JAR에 포함한다고 설명한다. SQLite 지원에서 JAR 외 native extraction/패키지 환경도 실제 양 OS에서 검증해야 한다.

DataGrip의 action/console 흐름, DBeaver의 JDBC driver와 capability별 기능, Oracle Worksheet의 transaction affordance, Postico의 간결한 데이터 탐색 참고점은 기존 R 항목과 유지된다. 초안 복구의 저장 방식·용량·TTL은 참고제품 내부 구현을 추정한 것이 아니라 사용자 SQL유실 우려를 반영한 제품 설계이다.

01의 G-01/T-04/T-12/T-19/T-20 및 ADD-DB/RELIABILITY/THEME → 02의 ADR-015~018 → 이 문서의 공식 근거 순으로 재검토했다. 기존 PostgreSQL-only 문장 검증 표현과 라이브러리 guard 책임의 충돌을 수정했다. Oracle을 단순 미래 옵션으로만 취급하지 않고 사용자 목표의 독립 검증 행으로 승격했다. SQLite에 PG TLS property를 적용하지 않으며 schema-less metadata와 dialect preview를 개발 지시한다. generic/document/graph 범위는 검증 상태와 미지원 경계를 노출한다. 성능 시험의 순서 조정은 기준 삭제가 아니다. 단계4 구현을 계속하고 각 미검증 항목을 NOT_RUN으로 유지한다.


## 추가 설계 대조

DataGrip의 실행 범위와 DBeaver의 DB별 탐색·쿼리 방식을 T-20에 다시 대조했다. Cassandra에서는 JDBC 드라이버가 제공하는 표 형식의 CQL 결과와 메타데이터를 사용할 수 있다. 등록할 드라이버 클래스는 `com.ing.data.cassandra.jdbc.CassandraDriver`이며 데이터 센터를 연결 URL에 명시할 수 있다. 권장 시험은 실제 Cassandra 노드의 값을 읽고 쓰는 것이다. [드라이버 공식 사용법](https://github.com/ing-bank/cassandra-jdbc-wrapper) · [DBeaver Cassandra](https://github.com/dbeaver/dbeaver/wiki/Cassandra) · [Apache Cassandra 실행 안내](https://cassandra.apache.org/doc/latest/cassandra/getting-started/cassandra-quickstart.html)

T-12의 동시 실행 시험과 ADR-019를 검토했다. 프로필은 여러 프로세스가 공유하고 미저장 워크시트는 해당 앱에 귀속된다. 초안의 소유권은 재시작 뒤 충돌과 유실을 방지하기 위한 제품 설계다.

추가 단계5 저장 검토: 메인 리뷰가 지적한 동시 저장 완료 순서 역전은 개발 결함으로 분류했다. 01 T-21→02 ADR-019→기존 SQL 유실 방지 목표를 순서대로 대조해 tab pending, background write 직렬화, content fingerprint 충돌 안내를 구현 지시했다. 이는 참고 제품의 내부 저장 구현을 추정하지 않는 독자 안전성 설계이며 파일 외부 writer 경쟁의 한계도 함께 명시한다.

지속 타이핑의 recovery starvation 검토: idle-only debounce에는 최대 보존 지연이 없다는 설계 누락을 수정했다. 01 최대5초 checkpoint 시험→02 idle/maximum-age 정책→UI 변경 이벤트/저장 완료 이벤트 정합성 순으로 재검토했다. 부모 view의 매 글자 강제 repaint는 구현상의 불필요한 부담으로 분류해 상태 전환 때만 요청한다. 정밀 입력지연 측정의 후순위는 유지한다.

T-22는 DataGrip에서 참고한 워크시트 실행 범위와 결과 영역을 편집 상태에서 함께 사용한다. 지연 수치는 같은 기기나 입력 경로에서 직접 측정한 값만 보고한다. 타 제품의 성능에 대한 비교 수치는 사용하지 않는다.

T-22의 연속 한글/emoji 입력 시험에서 수분간 진행이 멈췄다. 첫 정체 시점에 채집한 UI 스택은 자동 줄바꿈의 CoreText 폭 측정에 있었고, 줄바꿈을 끈 별도 실행에서는 가려진 창의 이벤트 루프가 대기 상태였다. 두 경우를 분리해 검증한다. DataGrip의 소프트 랩은 선택 가능한 표시 모드다. 알파의 SQL 워크시트와 셀 검사기는 가로 스크롤을 기본으로 정하고 같은 DB·입력·복구 조건으로 다시 검증한다. [DataGrip의 코드 편집기 표시 설정](https://www.jetbrains.com/help/datagrip/settings-editor-general.html)

DataGrip의 별도 SQL 파일을 편집하고 저장하는 흐름을 유지한다. 디스크에서 미리 발생한 변경은 충돌로 표시한다. Windows의 기존 파일 교체에는 원래 DACL을 보존하는 플랫폼 API를 사용한다. [DataGrip 파일 관리](https://www.jetbrains.com/help/datagrip/working-with-source-code.html) · [Windows 파일 교체 규약](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-replacefilew)

DataGrip의 콘솔별 세션 문맥과 SQL Developer의 명시적 롤백을 T-24에서 교차 검증한다. 두 워크시트는 각기 다른 PostgreSQL 연결이고 취소·거래 종료는 해당 탭 하나에 적용된다. [DataGrip 쿼리 콘솔](https://www.jetbrains.com/help/datagrip/query-console.html)

### T-23 참고 및 정합성 재검토 — 단계 3

[DataGrip Data editor and viewer](https://www.jetbrains.com/help/datagrip/data-editor-and-viewer.html)는 결과 표와 별도 cell value editor를 함께 설명한다. 이 참고점을 readonly bounded grid와 delivered-value Inspector에 대응하며, DB Workbench가 데이터 편집/정렬/필터 전체를 제공한다는 의미로 확대하지 않는다. [DBeaver Data Editor](https://dbeaver.com/docs/dbeaver/Data-Editor/)와 기존 R-DB-01의 페이지 탐색 참고는 loaded rows·다음 페이지·cap 표시 시험에 대응한다. Postico의 간결한 작업 공간 원칙은 별도 숨겨진 fetch 없이 읽기용 inspector를 여는 흐름에 유지한다.

01 T-23의 원문 요구 매핑→02의 실DB fixture/포커스/선택/가상화/clip 한도→기존 T-07/13/14/17 및 안전한 로컬 저장·데이터 제한 순서로 재검토했다. T-22 장시간 시험과 번호를 분리했고, 실제 OS 후보창·물리 마우스·정밀 성능을 이 자동화 합격으로 대체하지 않는다. hosted clipboard만 변경하고 로컬 clipboard는 전혀 접근하지 않는 제한은 기존 복사 기능 자체의 변경이 아니라 시험 실행 정책이다. 단계4에서 공용 GPUI event/selection API와 실제 JDBC 경로를 우선하여 추가한다.

T-23 own-window 캡처는 참고 제품 기능을 모방하는 것이 아니라 미검증 픽셀 증거를 분리하기 위한 시험 보완이다. 01의 PID 한정/hosted 전용 정책→02 OS별 창 지정 capture→기존 실제 OS 입력 미검증 경계를 재대조했다. 캡처 실패 시 전체 화면으로 우회하지 않는다.

시각 검수 수정의 단계 1→2→3 대조: DataGrip의 현재 데이터소스 문맥과 Postico의 간결한 연결 탐색 원칙에 맞춰 고정 PostgreSQL 표시를 실제 탭 프로필 설명으로 교정했다. 새 기능 범위를 늘리지 않고 연결 오인과 빈 상태 혼동을 제거한다.

DataGrip, DBeaver, SQL Developer, Postico의 자산과 독립적으로 제작한 아이콘을 사용한다. OS별 패키지에 식별 아이콘이 실제로 들어갔는지 T-15에서 검사한다.

T-25에서 DataGrip을 참고한 실행 키·세션 격리와 Postico에서 참고한 단순 연결 흐름을 실제 배포 리소스에 대조한다. 목표의 두 플랫폼, 제품 설계의 런타임 경로, 두 GUI 시나리오의 저장 정책과 다크 모드 마지막 복원을 다시 확인했다.

T-21의 두 앱 동시 저장을 원래 충돌 대화상자, 파일 권한 보존 및 수정된 SQL을 열린 탭에 유지하는 요구와 대조했다. Windows는 파일 끝을 넘는 범위에 비차단 잠금을 둘 수 있다. 프로세스 또는 핸들 종료 시 OS가 이를 회수한다. [Microsoft File Locking](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-lockfile)

단계1→2→3 복구 재검토: 이 수정은 새 UX가 아니라 기존 미저장 SQL 보존 및 트랜잭션 확인 요구의 불합치를 바로잡는다. DataGrip형 분리된 SQL/트랜잭션 확인에서 후속 취소는 전체 탭 닫기의 취소이므로 복구 원문도 보존해야 한다. 실제 SQLite 회귀 fixture는 수정 전 초안 삭제 FAIL을 재현했다.

SQL/세션 비동기 상태 정합성 재검토: DataGrip형 독립 편집·세션 작업은 종료 중 새 SQL 편집도 허용하므로, 이전 닫기 승인으로 미래 입력을 폐기해서는 안 된다. 단계1의 보존 기준과 단계2의 승인 revision 규칙으로 요구 무결성을 보완했고 기존 기능 범위를 유지한다.

로컬 파일을 유지하는 워크시트와 별개로 복구 자료의 실제 쓰기·삭제 완료를 확인한다. T-21의 비정상 종료 복구 및 opt-in 보관 정책을 제품 설계의 저장소 잠금·닫기 경로에 대조했다.

T-25 배포 검수에서 실행 파일의 링커 서명만으로는 리소스가 포함된 macOS 앱의 전체 서명이 유효하지 않음을 재현했다. 앱 단위 봉인, ZIP 인벤토리, Apple이 확인한 배포자·공증의 세 결과를 각각 검사한다. [Apple의 macOS 앱 열기 안내](https://support.apple.com/en-us/102445)

단계1→2→3 화면 정합성 재검토: DataGrip의 실행/트랜잭션 액션 접근성, Postico의 간결한 연결 설명을 유지하도록 좁은 창 wrapping과 SQLite transport 명칭을 정정했다. GPUI Kit 공식 TitleBar::window_options 계약을 따라 native/custom 제목 표시줄 중복을 없애고 앱 종료 확인 정책과 정합성을 맞췄다.

## Oracle SID 참고점

DataGrip은 Oracle 연결을 만들 때 SID와 서비스 이름을 고르게 하고 선택에 따라 입력 필드의 이름을 바꾼다. Workbench도 이 구분을 기본 연결에 표시한다. Thin 드라이버에 전달하는 TCP SID 형식은 Oracle의 `@host:port:SID` 예제를 따른다. [DataGrip Oracle 연결](https://www.jetbrains.com/help/datagrip/oracle.html) · [Oracle 19c JDBC 드라이버](https://docs.oracle.com/en/database/oracle/oracle-database/19/jajdb/oracle/jdbc/OracleDriver.html)

## OS 저장소와 워크시트 실행

DB Workbench의 비밀번호 정책은 프로젝트 설정이고, macOS 키체인의 항목 접근 권한과 Windows 로그온 사용자의 자격 증명 집합은 운영체제가 관리한다. 최초에 권한 대화상자가 보였는지는 저장 성공을 판정하는 기준이 될 수 없다. 워크시트 시험에서는 입력 원문과 실제 JDBC 질의를 각각 확인한다. [Apple 키체인 접근 안내](https://support.apple.com/guide/mac-help/kychn002/mac) · [Microsoft 자격 증명 읽기](https://learn.microsoft.com/windows/win32/api/wincred/nf-wincred-credreadw)

## Windows 설치 프로그램

Windows Installer는 배포자 인증서로 MSI에 서명할 수 있다. 이 미리보기는 서명 상태를 다운로드 안내에 표시하고, 체크섬과 실제 설치 시험을 릴리스 검수에 포함한다. [Microsoft 설치 패키지 서명 안내](https://learn.microsoft.com/windows/win32/msi/authoring-a-fully-verified-signed-installation)

## 공유 JDBC 드라이버의 참고점

DataGrip의 Data Sources and Drivers 대화상자는 드라이버 파일과 기본 설정을 한 곳에서 정의하고 데이터 소스가 해당 드라이버를 선택하게 한다. DB Workbench도 연결별 접속 정보와 재사용할 드라이버 구성을 나눈다. [DataGrip 공식 안내](https://www.jetbrains.com/help/datagrip/data-sources-and-drivers-dialog.html)

DBeaver의 Driver Manager는 드라이버에 하나 이상의 로컬 JAR과 JDBC 클래스를 등록할 수 있다. Oracle SQL Developer에는 추가 JDBC 드라이버를 애플리케이션 환경설정에 등록하는 방식이 있다. DB Workbench는 여기에 DBMS별 기본값과 기존 연결별 버전 고정을 함께 제공한다. [DBeaver Driver Manager](https://dbeaver.com/docs/dbeaver/Driver-Manager/) · [Oracle SQL Developer 환경설정](https://docs.oracle.com/en/database/oracle/sql-developer/24.3/rptug/sql-developer-concepts-usage.html)

## 주요 클라이언트의 기능 목록과 우선순위

[4개 제품의 18개 작업별 비교](CLIENT-COMPARISON.ko.md)는 DataGrip, DBeaver, Oracle SQL Developer, Postico 2의 문서 근거와 DB Workbench 공개판의 격차를 함께 보여준다. 자동완성·내보내기·편집을 출시 기능과 구분하고, 기존의 입력 지연·데이터 보존 시험을 새 기능의 합격 기준에 반영했다.
