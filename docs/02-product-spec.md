# DB Workbench — 2단계: 상세 제품·기술 기획서

작성 2026-12-03, 기획 기준선 v0.1. 이 문서는 구현 사실이 아니라 개발 및 검토의 계약이다. 목표와 합격 기준은 [01-goals-and-tests.md](01-goals-and-tests.md), 제품별 참고와 전면 정합성 검토는 [03-reference-review.md](03-reference-review.md)에 있다. 외부 제품의 기능을 복제 완료했다고 주장하지 않는다.

## 다음 워크시트 개발판의 상세 설계

기존 읽기 전용 결과표와 단일 선택 실행이 출발점이다. 새 테이블 편집기와 수동 커밋 초기화, 다중 커서 편집, Oracle 루틴 결과표의 상태 전이·실패 복구·구현 순서를 별도 설계에 정의한다. [워크시트 편집 설계](WORKSHEET-EDITING-PLAN.ko.md)

## 1. 제품 정의와 의사결정

DB Workbench는 JDBC 기반의 로컬 데스크톱 SQL 작업 공간이다. 숙련 개발자의 키보드 작업 효율을 DataGrip에서 참고하고, 처음 연결하는 사용자의 화면 복잡도는 Postico를 참고해 낮춘다. 사용자가 현재 어떤 DB·사용자·세션·트랜잭션에서 실행하는지를 항상 알아볼 수 있어야 한다.

### 아키텍처 결정표

| ADR | 결정 | 이유 | 검증/재검토 |
|---|---|---|---|
| ADR-001 | `jdbc-for-rust`와 `db-workbench` 독립 저장소 | 재사용 라이브러리와 제품의 수명·릴리스 분리 | T-02/T-18 |
| ADR-002 | 번들 Java 런타임을 별도 프로세스로 실행 | 사용자의 명시 선택; 실제 수정 없는 JDBC 드라이버 실행 우선 | T-01/T-08/T-15 |
| ADR-003 | 기존 자체 Rust JVM은 연구 경로 | 제품 지원과 연구 실행 범위를 혼동하지 않음 | 호환성 표 분리 |
| ADR-004 | UI → db-core → jdbc-for-rust → worker → JDBC JAR → DB | UI·VM 객체 분리, 장애 격리 | T-02 |
| ADR-005 | 새 SQL 탭은 기본 전용 DB 세션 | 탭 간 commit/rollback의 숨은 영향 방지 | T-03/T-09 |
| ADR-006 | 세션당 한 실행 작업, 다른 세션 병렬 | JDBC connection/statement 동시성 제한을 단순화 | T-03/T-08 |
| ADR-007 | 일반 설정 SQLite, 비밀은 OS store | atomic 저장·마이그레이션과 OS 인증정보 관리 분리 | T-10/T-11 |
| ADR-008 | GPUI는 P2 시제품 후보 | 한글·그리드·접근성·양 OS 실측 필요 | T-13/T-15 실패 시 대안 ADR |
| ADR-009 | 초기 실행은 단일 문장/명시적 선택 | 미검증 SQL 스크립트 분리 실행 방지 | T-04 |
| ADR-010 | 읽기 전용 결과와 bounded fetch | 초기 데이터 변경·메모리 위험을 제한 | T-05/T-07 |
| ADR-011 | PostgreSQL/Oracle/SQLite의 개별 호환성 게이트 | 실제 검증 조합만 지원 | T-01/T-19 |
| ADR-012 | SQL 기록 기본 off, 초안 복구 opt-in | SQL 자체에 비밀·개인정보가 있을 수 있음 | T-12 |
| ADR-013 | 비밀 참조를 profile ID와 connection identity에 결합 | endpoint/user/driver 변경 시 다른 DB로 비밀 자동 전송 방지 | T-03/T-11 |
| ADR-014 | PostgreSQL TLS 기본 verify-full, 완화는 명시 동작 | 암호화뿐 아니라 서버 신원 검증을 기본 제공 | T-16 |

macOS ARM64와 Windows x64는 모두 대상이다. 지원 최소 OS·Java 배포판/버전·pgJDBC 버전·DB 버전은 버전 고정표를 실제 CI/통합 시험에 맞춰 작성한다. 확인하지 않은 최신 버전을 기획 문서에서 임의 지정하지 않는다. 최초 공개 소스와 정식 배포 지원 상태는 구별한다.

## 2. 사용자·작업·정보 구조

### 주요 사용자

- 개발자: 여러 개발/운영 연결을 오가며 짧은 쿼리를 실행하고 오류를 고친다.
- 분석 사용자: 결과를 탐색·복사하고 큰 결과의 로딩 상태와 제한을 이해해야 한다.
- DB 관리 사용자: 수동 트랜잭션, 스키마·타입 정보, 연결 상태를 우선 확인한다.

첫 사용의 성공은 새 연결 등록→테스트→SQL 탭→SELECT 1→결과 복사다. 매일 사용하는 경로는 최근 프로필 검색→SQL 탭 재사용→선택 실행→다음 배치→종료다. 단축키 도움말과 명령 검색은 화면 기능과 같은 action registry에서 생성한다.

### 주 화면 와이어프레임

```text
┌ DB Workbench ──────────────────────────────── ⌘⇧A / Ctrl⇧A 명령 찾기 ┐
│ [+ 연결] [검색...]                    연결/작업 상태 요약       [설정] │
├──────────────────┬──────────────────────────────────────────────────┤
│ 연결             │ SQL 1 •    SQL 2      [+ SQL]                    │
│ ● local-dev      ├──────────────────────────────────────────────────┤
│   ▾ postgres     │ local-dev / appdb / analyst · 세션 3              │
│     ▾ public     │ [▶ 실행] [■ 취소] Auto-commit ▾  [Commit][Rollback]│
│       Tables     ├──────────────────────────────────────────────────┤
│       Views      │ 1  SELECT ...                                     │
│   ○ staging      │ 2  FROM ...                                       │
│                  │         실행 범위: 선택 2–4행 / 문서 전체 1문장    │
│                  ├───────── 결과 / 메시지 ──────────────────────────┤
│                  │ # │ id : bigint │ name : text │ created : ...     │
│                  │ 1 │ ...         │ ...         │ ...               │
│                  │   │ <NULL>      │ ''          │ ...               │
│                  ├──────────────────────────────────────────────────┤
│                  │ 200행 로드 · 0.14s · 더 있음 [다음 200행]          │
└──────────────────┴──────────────────────────────────────────────────┘
```

좁은 창에서 탐색기를 접고 편집/결과를 전환한다. 결과 그리드는 가로 스크롤을 제공한다. 접속 대상을 숨긴 채 SQL만 전체 화면으로 만들지 않는다. 세션 표시줄은 편집기와 결과 사이에서 계속 보이며 세션 상태가 바뀌면 색과 문구가 함께 바뀐다. 색만으로 production/연결/오류를 구별하지 않는다.

### 화면 목록과 책임

| 화면 | 필수 내용 | 빈/로딩/오류 상태 |
|---|---|---|
| 시작 | 연결 추가, 최근 프로필, 단축키 도움 | 프로필 없으면 연결 등록 CTA |
| 연결 편집 | 이름, DB 종류, URL/host fields, 사용자, password 정책, JAR, class, TLS, 고급 속성 | 필드 오류를 해당 위치에 표시 |
| 드라이버 | 등록 파일 경로, hash/버전, class, 기능 지원 | 파일 없음/바뀜/미지원 구분 |
| 탐색기 | 프로필 검색, schema/table/view/column | 미로드·로딩·빈 목록·권한 오류·미지원 구분 |
| SQL 탭 | SQL, 세션, 실행 범위, 상태, 시간 | 미연결/연결 중/실행 중/실패 |
| 결과 | 컬럼 타입, 가상 행/열, 복사, 배치 상태 | 0행과 오류와 업데이트 수를 구별 |
| 메시지 | 안전한 오류, SQLState/code, 경과 시간 | 원문 SQL/비밀 자동 출력 안 함 |
| 설정 | 테마, 글꼴, 행/바이트 제한, timeout, 키맵, 보안/저장 | 적용 실패 후 이전 값 유지 |
| 종료 확인 | 변경 SQL, 미완료 트랜잭션, 진행 작업 | 관련 선택만 표시; 저장 실패 시 닫지 않음 |

## 3. 연결·드라이버 관리

### 프로필 스키마와 표시

프로필 ID는 이름·URL 변경과 독립적인 안정 식별자다. 이름, DB dialect, host/port/database 또는 JDBC URL, username, driver ID, public properties, secret references, timeout, environment label, color hint, created/updated timestamp를 가진다. username/hostname도 민감할 수 있으므로 공개 진단에는 포함하지 않는다.

기본 폼은 DB 선택→호스트/포트/DB→사용자/암호→드라이버→테스트 순이다. 고급 JDBC URL 입력은 별도 모드다. URL의 userinfo나 `password`, `token`, `secret` 계열 파라미터를 평문 profile 저장에 넣지 않는다. 안전하게 분리할 수 없는 URL은 저장을 거부하고 사용자에게 별도 비밀 필드 사용을 안내한다. JDBC 속성은 명시된 비밀 분류와 public allowlist를 거치며 알 수 없는 속성을 무조건 비밀이 없다고 판단하지 않는다.

저장된 비밀 참조는 profile ID와 connection identity hash(endpoint/database/user/driver)를 함께 묶는다. endpoint/user/driver가 바뀌면 기존 비밀을 자동 전송하지 않고 참조를 무효화하거나 재입력을 요청한다. 단순 표시 이름 변경은 비밀을 유지할 수 있다. TLS는 PostgreSQL `verify-full`을 기본값으로 제안하며 호스트/CA를 검증한다. 로컬 개발용 완화는 사용자가 명시 선택해야 하고 현재 모드를 연결 화면과 상태에 표시한다.

비밀번호 정책은 `저장 안 함`, `앱 종료까지`, `OS 보안 저장소에 저장`을 제공한다. 기본은 저장 안 함이다. 저장소 사용이 실패하면 사용자에게 알려 메모리만 사용한다. 동의 없이 로컬 파일 암호화나 평문으로 fallback하지 않는다.

### 드라이버 등록

사용자가 명시적으로 선택한 로컬 JAR만 로드한다. 등록 시 파일 존재/읽기/확장자/크기/구조, 서비스 제공 클래스 또는 입력 클래스, SHA-256을 확인한다. JAR은 실행 코드라는 사실을 등록 화면에 짧게 설명한다. hash가 바뀌면 재확인한다. 임의 URL 자동 다운로드·실행은 MVP에 넣지 않는다. 드라이버 JAR과 Java runtime의 재배포 조건은 각각 확인하며 사용자가 등록한 드라이버를 공개 저장소에 포함하지 않는다.

드라이버 기능은 Supported/Unsupported/Unknown으로 구별한다. 구조 분석 성공을 Driver 인스턴스 생성 성공으로 표시하지 않는다. 오류는 `파일을 읽을 수 없음`, `클래스 없음`, `런타임 시작 실패`, `인증 실패`, `네트워크/TLS 실패`, `기능 미지원`으로 분류하되 SQLState/vendor code를 함께 제공한다.

### 연결 동작

연결 테스트는 일시 세션을 열어 드라이버·인증·접속을 검증하고 반드시 닫는다. 성공한 테스트 세션을 몰래 SQL 탭 세션으로 재사용하지 않는다. 테스트가 사용자의 트랜잭션 상태를 변경하지 않게 별도 연결을 사용한다. 연결 버튼은 새 epoch를 발급하며 이전 연결 결과는 무시한다.

연결 해제는 작업 중단 요청→결과/statement 정리→미완료 트랜잭션 선택→connection close→worker 종료/반환 순이다. 실제 종료를 확인하기 전에 Disconnected 성공 표시를 하지 않는다. 대기 한계 초과 시 강제 worker 종료를 제공하고 DB의 최종 트랜잭션 결과가 불확실할 수 있음을 표시한다.

## 4. SQL 편집기와 탭 정책

탭은 `tab_id`, `profile_id`, `session_id/epoch`, SQL buffer, dirty flag, selection/caret, job, result view, transaction status를 가진다. 새 탭은 독립 세션을 사용한다. 연결을 바꾸기 전에 진행 작업과 수동 트랜잭션을 처리해야 한다. 동일 프로필의 탭이라고 같은 세션이라는 인상을 주지 않도록 세션 번호를 표시한다. 향후 공유 세션 기능을 추가한다면 명시 opt-in, 공유 배지, 관련 탭 목록, commit 영향 확인이 필요하다.

초기 실행 규칙:

1. 선택이 있으면 해당 UTF-8 범위를 강조하고 하나의 명령으로 실행한다.
2. 선택이 없으면 문서 전체를 실행 대상으로 한다. 선택/전체 어느 경우든 연결 dialect의 library guard로 전체 입력을 검증하여 정확히 한 문장인 경우만 허용한다.
3. 드라이버가 여러 SQL을 받아 실행할 수 있으므로 앱 코어는 라이브러리가 공개한 단일 문장 검증 helper를 사용한다. 라이브러리 역시 모든 execute 진입에서 같은 dialect별 single-statement 정책을 강제한다. parse 실패 또는 여러 문장 검출은 명확히 거부하며 사용자 확인으로 우회하지 않는다. 이는 메인 리뷰에서 동결한 새 고수준 라이브러리 계약이며 기존 연구용 JDBC trait의 호환성을 변경한 것으로 표시하지 않는다.
4. 문자열, 주석, PostgreSQL dollar quote, Oracle PL/SQL 블록 안의 세미콜론을 단순 분리하지 않는다.
5. 초기에는 파라미터 바인딩 API가 코어에 존재하고 UI 입력 방식은 명시 placeholder 지원 범위를 표시한다. 문자열 치환으로 SQL 값을 조립하지 않는다.
6. 실행 중에도 편집은 가능하다. job에는 실행 당시 SQL snapshot의 식별자와 범위를 보관하고 현재 편집 buffer로 결과를 재해석하지 않는다.

편집 기능은 글꼴/탭 폭/줄 번호, 기본 SQL 구문 강조, undo/redo, 찾기, 선택, OS clipboard, 파일 열기/저장이다. 서버에 보내는 SQL과 UI 구문 강조 parser는 분리한다. 문서와 선택은 Unicode byte/character/UTF-16 좌표 변환을 명시하여 한글·이모지에서 오류 위치가 틀어지지 않게 한다. 드라이버가 위치를 제공하지 않는 오류는 메시지 패널에 표시한다.

IME 조합 중 Enter는 조합 확정 우선이며 실행 action이 중복 발동하면 안 된다. focus owner가 편집기일 때만 편집 단축키가 작동하고 결과 그리드의 복사는 셀 선택에 적용된다. action 활성화 조건은 메뉴/버튼/키보드에서 동일해야 한다.

변경된 탭 닫기는 `파일에 저장`, `폐기`, `계속 편집`을 제공한다. SQL 파일 저장 실패 시 탭은 열린 상태를 유지한다. 초안 복구 opt-in 사용자는 앱 전용 저장소에서 복구할 수 있으나 실제 DB 세션/트랜잭션/진행 작업은 복원하지 않는다.

## 5. 키보드 설계

DataGrip의 OS별 기본 키맵을 기준으로 사용자가 익숙한 동작을 배치한다. 전체 IDE 키맵을 복제하지 않고 구현된 action만 노출한다. 아래 `제품 정책` 행은 DataGrip의 특정 DB action과 동일하다고 단정하지 않는다. 공식 키맵 링크와 확인 범위는 03에 있다.

| 동작 | macOS | Windows | 근거/상태 |
|---|---|---|---|
| 실행 | Cmd+Enter | Ctrl+Enter | DB 실행 관례; macOS 실행 문서/실기 검증 대상 |
| 실행 중단 | Cmd+F2 | Ctrl+F2 | DataGrip Stop 기반, 포커스/노트북 Fn 조합 검증 |
| 명령 찾기 | Cmd+Shift+A | Ctrl+Shift+A | 공식 기본 키맵 |
| 찾기 | Cmd+F | Ctrl+F | 공식 기본 키맵 |
| 바꾸기 | Cmd+R | Ctrl+R | 공식 기본 키맵; MVP 범위에서 구현 여부 표시 |
| 저장 | Cmd+S | Ctrl+S | 공식 기본 키맵 |
| undo / redo | Cmd+Z / Cmd+Shift+Z | Ctrl+Z / Ctrl+Shift+Z | 공식 기본 키맵 |
| 주석 전환 | Cmd+/ | Ctrl+/ | 공식 기본 키맵, 문자열 경계 시험 |
| 다음 / 이전 탭 | Cmd+Shift+] / Cmd+Shift+[ | Alt+Right / Alt+Left | 공식 기본 키맵 |
| 설정 | Cmd+, | Ctrl+Alt+S | 공식 기본 키맵 |
| 다음 영역으로 이동 | F6 / Shift+F6 | F6 / Shift+F6 | 제품 정책; DataGrip refactor와 혼동 안내 |
| 새 SQL 탭 | 메뉴/명령 팔레트, 사용자 매핑 | 메뉴/명령 팔레트, 사용자 매핑 | 확정 전 임의 IDE shortcut 충돌 방지 |
| commit / rollback | 버튼/명령 팔레트, 사용자 매핑 | 버튼/명령 팔레트, 사용자 매핑 | VCS Commit 키를 DB commit으로 무조건 차용하지 않음 |

키맵 레코드는 action ID, OS, context, key chord, 사용자 override로 저장한다. 동일 context의 중복 매핑을 감지하고 충돌을 표시한다. 물리 키 위치와 입력된 문자는 구별하며 한글 키보드 layout과 OS 입력기 전환키를 시험한다. 미구현 completion/format/reformat 등의 키를 눌러 아무 동작 없이 성공한 듯 처리하지 않는다. 키맵 도움 화면은 action registry에서 생성해 문서와 코드의 불일치를 줄인다.

## 6. 결과 그리드·타입·복사

결과 응답은 `Rows { columns, result_id, first_batch, continuation }`, `UpdateCount`, `NoResult`, `Error`로 구별한다. 다중 결과는 향후 별도 capability로 도입하며 현재는 미지원 결과를 조용히 버리지 않는다. 결과는 실행 당시의 세션/SQL snapshot에 귀속된다.

컬럼에는 표시명, 원본 이름/테이블 정보(가능한 경우), JDBC type code, vendor type name, nullable tri-state, precision/scale, signed 여부를 담는다. 값은 Null, Bool, I32, I64, ExactDecimal, Float, Text, Binary, Date, Time, Timestamp/OffsetTemporal, Unsupported로 구분한다. decimal과 64비트 정수는 JSON number 또는 f64로 손실하지 않으며 문자열+타입 태그 또는 정밀 이진 표현을 사용한다. timestamp는 원본 타임존/offset 의미를 보존하고 UI 표시 timezone은 별도 설정이다.

표시 정책:

- NULL은 옅은 `NULL` 배지, 빈 문자열은 `''`로 표시하고 복사 규칙을 구별한다.
- 숫자는 오른쪽 정렬, 텍스트는 왼쪽 정렬, 바이너리는 크기와 제한된 hex preview를 표시한다.
- 긴 셀은 4 KiB 표시 미리보기로 제한하며 이미 전달된 값을 별도 inspector에서 펼쳐 볼 수 있다. worker의 `max_cell=1 MiB`를 초과하는 값은 `ValueTooLarge`로 실패하고 제한 이유를 표시한다. 초과 원문을 재요청하거나 streaming LOB를 제공하는 기능은 MVP에 넣지 않는다. inspector는 전달받은 값만 표시한다.
- 현재 그리드는 읽기 전용이다. 편집 가능해 보이는 입력 커서를 노출하지 않는다.
- 셀/행/직사각형 선택과 copy를 지원한다. TSV 복사에서 탭·개행·따옴표 escaping, NULL marker를 문서화한다. 클립보드에는 사용자가 선택한 값만 명시 동작으로 복사한다.
- 행/컬럼 가상화는 렌더링 비용만 줄이며 데이터 저장 메모리 제한을 대체하지 않는다.

fetch 기본값은 200행이다. 보유 결과는 10,000행 또는 64 MiB payload 중 먼저 도달하는 한계에서 중지한다. 한 셀의 원본 값도 worker 단계에서 길이/크기 제한을 적용하여 UI에 도달하기 전에 전체 거대 payload가 할당되지 않게 한다. 지원하지 않는 스트리밍 타입은 제한 이유를 전달한다. 행 상한과 SQL LIMIT은 별개다. 사용자 쿼리를 임의로 재작성하지 않고 driver maxRows/fetch 기능을 정책에 맞게 사용한다.

`더 있음`은 실제 다음 행 확인/드라이버 정보가 있을 때만 표시한다. 정확한 전체 행 수를 알 수 없으면 `200행 로드`라고 표시한다. 상한 도달 시 `10,000행 제한으로 중지됨`과 이미 가진 데이터 보존을 안내한다. 재실행은 명시 사용자 action이며 이전 읽기 결과의 연속 페이지인 듯 표시하지 않는다. 갱신 SQL의 결과는 `영향받은 행 0`도 정상 성공으로 표현한다.

## 7. 실행 모델·상태 전이·프로세스 수명

### 역할 경계

- UI는 사용자 action을 코어 command로 변환하고 typed event로 상태를 갱신한다.
- db-core는 profile/session/job/result IDs, 상태 machine, 저장 정책, 비밀 참조, dialect metadata 정책을 담당한다.
- jdbc-for-rust는 Java worker 시작, 프로토콜, Java/JDBC 객체 수명, 실제 드라이버 기능과 오류를 담당한다.
- Java worker는 JDBC JAR을 로드하고 실제 connection/statement/result set을 소유한다.

UI는 `ConnectionWorker`가 소유한 세션 전용 백그라운드 thread에 `submit(Command) -> JobId`로 작업을 전달하고, `poll() -> Option<WorkerEvent>`로 이벤트를 처리하는 방향을 따른다. `cancel`은 nonblocking이며 UI에서 동기 JDBC 호출을 직접 수행하지 않는다. Profile/Store와 transaction/result 상태는 코어 경계를 통과한다. 정확한 시그니처는 정본 계약에서 고정한다.

공개 IPC와 Rust API의 구체적 필드/프레이밍/버전은 메인 에이전트가 관리하는 라이브러리 계약을 정본으로 삼는다. 이 기획의 구현 가정과 충돌하면 임의 별도 wire format을 만들지 않고 정합성 검토를 요청한다. 최소 계약은 protocol version, request ID, session epoch, command ID, 명시 result/error, typed values, bounded frame, cancellation control path를 포함해야 한다. 비밀은 process argv/로그에 넣지 않고 연결된 stdin/IPC를 통해 전달한다.

### 상태 전이

| 상태 machine | 정상 경로 | 오류/경합 경로 |
|---|---|---|
| 연결 | Disconnected→Connecting→Connected→Closing→Disconnected | Connecting→Failed; Connected→Lost/NeedsReconnect |
| 작업 | Queued→Running→Fetching→Completed | Running→CancelRequested→Cancelled; 어느 단계든 Failed/Unknown |
| 결과 | NotAvailable→Loading→Partial→Exhausted | Partial→Limited; Loading/Partial→Failed/Closed |
| 트랜잭션 | AutoCommit / ManualClean→ManualActive→ManualClean | 오류/응답 유실→Unknown; 종료 중 명시 resolve |

`CancelRequested`는 성공이 아니다. `Unknown`은 성공과 실패 어느 쪽도 단정하지 않는다. session epoch와 job ID가 맞지 않는 이벤트는 이전 세션의 지연 이벤트로 기록하고 UI에 적용하지 않는다. result ID는 소유 세션/job과 함께 검증한다.

세션별 실행 큐는 길이 1을 기본으로 한다. 실행 중 같은 탭의 실행 버튼은 disabled이며 큐잉을 숨겨 두지 않는다. 메타데이터를 같은 connection에서 조회해야 한다면 실행과 직렬화한다. 다중 세션은 병렬 수행 가능하되 프로세스/연결 개수 상한을 설정으로 제한한다. 한 세션이 멈춰도 다른 세션과 UI가 계속 응답해야 한다.

### 취소·timeout

연결 timeout 기본 제안은 10초, query timeout 30초이며 0(무제한)은 명시 사용자 설정으로만 허용한다. 값 범위·단위·드라이버 적용 가능 여부를 UI에 표시한다. query timeout에는 worker command wall clock과 JDBC query timeout의 의미 차이를 기록한다. fetch timeout 역시 별도 고려해야 하며 실행 완료 후 읽기가 무한 대기하는 경로를 방치하지 않는다.

취소 채널은 실행 JDBC 호출이 차단되어 있어도 수신 가능해야 한다. Statement.cancel이 드라이버에 의해 거부되면 Unsupported/Failed를 표시한다. 취소 요청 후 유예시간(제안 5초)을 넘기면 `응답 없음: 세션 종료`를 제공한다. 프로세스 강제 종료 시 그 세션의 모든 handle을 폐기하고 미완료 transaction은 Unknown으로 취급한다. 재연결 시 SQL을 재전송하지 않는다.

### 정리 순서

조회 완료/행 상한/오류/취소에서 result set과 statement를 닫는다. manual transaction은 사용자 commit/rollback 전까지 connection에서 유지할 수 있으나 결과 cursor는 방치하지 않는다. 탭 닫기/앱 종료는 진행 job 취소→자원 정리→transaction 처리→connection close→worker 종료를 추적한다. close 자체 실패도 표시·기록하며 drop만으로 모든 원격 정리가 성공했다고 간주하지 않는다.

## 8. 트랜잭션 UX

탭의 세션 표시줄에 Auto-commit 또는 Manual을 항상 노출한다. Manual에서 SQL 실행 후 트랜잭션 상태는 DB/드라이버로 확인 가능한 범위를 반영한다. SQL 문장의 첫 단어만 보고 read/write를 완전히 판정하지 않는다. `ManualActive`는 미완료 작업 존재를 보수적으로 표시할 수 있으며 정확한 서버 상태를 알 수 없으면 Unknown을 사용한다.

manual→auto 변경은 암묵 commit이 일어날 수 있으므로 미완료 transaction에서 즉시 setAutoCommit(true)를 호출하지 않는다. `Commit 후 변경`, `Rollback 후 변경`, `취소`를 제공한다. 연결 변경/탭 닫기/앱 종료에도 같은 resolve 정책을 사용한다. 사용자가 Commit을 눌렀지만 응답을 받지 못한 경우 성공 toast를 띄우지 않는다. 연결을 다시 만든 후에는 이전 transaction을 복원하지 않는다.

DDL의 자동 commit이나 PostgreSQL 오류 후 transaction aborted 상태처럼 DB별 의미는 capability/진단으로 표시한다. 복구 가능한 실패라도 쓰기 SQL을 자동 재실행하지 않는다. UI의 production label은 실수 방지 정보이며 DB 권한을 대신하지 않는다.

## 9. 메타데이터와 dialect

탐색기 계층은 profile→catalog/schema→tables/views→columns다. DB가 catalog나 schema를 제공하지 않으면 해당 계층 생략 여부를 capability로 결정한다. 펼친 노드 단위로 지연 로딩하고 요청 ID/epoch를 검증한다. 캐시는 세션에 귀속하며 새로고침/재연결 시 무효화한다. metadata 오류를 빈 목록으로 표현하지 않는다.

코어 API는 catalogs, schemas, tables(type filter), columns, primary_keys 등의 typed 요청을 제공한다. UI가 시스템 카탈로그 SQL을 조립하지 않는다. JDBC metadata 결과를 원본 nullable unknown과 함께 보존한다. table preview SQL 생성은 dialect.quote_identifier와 qualified name 함수로만 수행한다. 식별자에 `"`, 공백, Unicode, SQL 예약어가 있어도 인용을 유지한다. PostgreSQL LIMIT과 Oracle FETCH FIRST의 버전/지원 상태를 분리한다.

## 10. 로컬 저장과 비밀 관리

### 디렉터리와 데이터 범주

macOS의 사용자 Application Support, Windows의 사용자 LocalAppData에 앱 전용 디렉터리를 만든다. 실제 경로는 플랫폼 디렉터리 API를 사용하고 사용자 홈 문자열을 직접 이어 붙이지 않는다. 설정은 현재 사용자 권한으로 제한한다. SQL 파일은 사용자가 지정한 경로에 저장한다.

| 데이터 | 저장 위치 | 기본값 | 정책 |
|---|---|---|---|
| 프로필/일반 설정/키맵 | `state.sqlite3` | 저장 | secret value 금지, schema version, transaction |
| 비밀번호/토큰/민감 property | macOS Keychain / Windows Credential Manager | 저장 안 함 | opt-in, 안정 profile ID로 lookup |
| 현재 실행 credential | 최소 수명 메모리 | 연결 중 | Debug/clone 최소화, 종료 시 제거 |
| SQL 파일 | 사용자 지정 파일 | 명시 저장 | 평문 파일임을 일반 저장 UX로 표시 |
| 복구 초안 | 앱 로컬 drafts | off | opt-in, 보관 기간·삭제·민감성 안내 |
| SQL 실행 기록 | 후속 history store | off | opt-in, 7/30/90일, 삭제/만료 |
| 결과 데이터 | 메모리 | disk 저장 안 함 | bounded cache, 종료 시 폐기 |
| 진단 로그 | 앱 로그 폴더 | 최소 진단 | 비밀·SQL·전체 결과 제외, 회전/보존 |
| driver JAR | 사용자 선택 경로 | 등록만 | 자동 복사/동기화/공개 금지 |

secret_refs의 store_id는 profile ID뿐 아니라 connection identity에 바인딩한다. URL/사용자/driver 변경 시 새로운 대상에 기존 비밀을 자동 보내지 않으며, 이름/테마 변경은 identity를 바꾸지 않는다.

SQLite 사용은 이 제품의 설계 결정이다. 참고 제품들이 모두 SQLite를 사용한다고 주장하지 않는다. SQLite는 다중 레코드 수정의 원자성, 스키마 마이그레이션, 키맵/프로필 조회에 적합하고 비밀은 저장하지 않는다. 단순 UI preference도 일관된 transaction 안에서 저장한다. 크래시 복구에 필요한 journaling을 사용하되 WAL/SHM/백업에도 비밀이 없다는 시험을 포함한다.

### 로컬 스키마

SQLite의 `PRAGMA user_version`으로 스키마를 식별한다. v2의 `profiles(id, body)`는 검증된 JSON 프로필과 등록한 driver 파일들의 경로·SHA-256을 함께 저장한다. `preferences(id, body)`, `keybindings(action, chord)`, `secret_deletions(credential_key)`는 각각 설정, 단축키, OS 저장소에서 삭제할 자격 증명 키를 담는다. `drafts(tab_id, title, sql, profile_id, updated_at)`는 복구를 켰을 때만 작성한다. 비밀번호는 사용자 OS의 보안 저장소나 현재 프로세스의 메모리에 둔다.

### 저장 실패와 복구

DB schema upgrade는 백업→migration transaction→검증 순이며 실패 시 기존 파일을 보존한다. 더 최신 버전 schema를 구버전 앱에서 덮어쓰지 않는다. 저장소 손상 시 새 DB로 자동 초기화하여 프로필을 지우지 않고 복구/백업 선택을 제공한다. 프로필 삭제와 OS secret 삭제는 분산 transaction이 아니므로 잔여 secret 삭제 실패를 안내하고 재시도 큐를 둔다. 비밀 삭제가 실패했다고 프로필을 숨긴 채 잔여 값을 영구 방치하지 않는다.

로컬 암호화를 자체 구현하지 않는다. OS store를 사용할 수 없을 때는 password save만 비활성화하고 세션 이용은 가능하게 한다. 로그에서 원문 JDBC URL은 생략하며 오류 문자열과 nested exception도 마스킹한다. SQL에 비밀이 포함될 수 있으므로 SQL text를 debug trace의 기본 필드로 사용하지 않는다.

## 11. 비기능 품질과 성능 예산

초기 제품 목표 수치는 실측 후 확정한다. 다음은 구현에서 지켜야 할 자원 제한과 시제품 비교 기준이다.

| 항목 | 초기 기준 | 검증 |
|---|---|---|
| 결과 batch | 200행 | T-07 row count 및 payload |
| 결과 보유 | 10,000행 / 64 MiB payload | 먼저 도달한 상한에서 중지 |
| 셀 미리보기 | 4 KiB | 긴 UTF-8 경계에서 안전 절단 |
| worker 셀 값 상한 | 1 MiB | 초과 시 ValueTooLarge, inspector는 전달된 값만 표시 |
| 입력 반응 | p95 100ms 목표 | 실제 IME/키 입력 측정 |
| 스크롤 | p95 frame 33ms 목표 | 10만×20 / 1만×200 가상 데이터 |
| 취소 UI 표시 | 요청 후 100ms 목표 | UI event 지연 측정 |
| 강제 종료 제안 | 취소 후 5초 무응답 | 드라이버별 비교 |
| 연결/조회 timeout | 10초 / 30초 기본 제안 | 환경에 맞게 설정 가능 |
| 누수 | 1,000회 반복 후 기준선 복귀 | DB 세션/handle/RSS 측정 |

driver fetch size는 힌트일 수 있다. Java heap/RSS까지 측정하고 PostgreSQL에서 streaming을 위한 auto-commit/transaction 조건이 필요하면 사용자 transaction 의미를 훼손하지 않는 설계를 채택한다. fetch-size 숫자만 설정하고 메모리 제한을 만족했다고 간주하지 않는다. worker heap 제한 또는 process별 자원 예산을 도입할 때 OOM을 세션 실패로 처리하고 UI는 유지한다.

접근성은 모든 버튼의 이름, focus order, error announcement, 색 외의 상태 표시, 폰트 배율, 키보드-only 경로를 포함한다. 키보드 focus/한글 IME는 원문 필수이며, 고대비·스크린리더·DPI는 추가 설계 요구 ADD-A11Y로 추적한다. GPUI가 원문 필수 목표를 충족하지 못하면 대안 프레임워크를 비교하고 ADR-008을 재검토한다. ADD-A11Y의 제한은 공개하고 별도 개선 계획을 기록한다. 대안으로 변경해도 SQL/코어/보안/플랫폼 요구는 그대로 유지한다.

## 12. 패키징·호환성·Gitflow

라이브러리의 runtime bundle 위치와 checksum을 검증하고 임의 PATH java를 조용히 우선하지 않는다. 개발용 외부 Java 설정과 배포용 번들 실행은 구별한다. 앱 설치 후 별도 Java 설치 없이 실행되는지를 깨끗한 환경에서 시험한다. Java 배포판, 드라이버, Rust crate, UI framework의 라이선스/NOTICE와 SBOM을 정리한다. 사용자 제공 JDBC JAR은 기본 배포물에 넣지 않는다.

macOS ARM64는 `.app` 구조/아이콘/runtime 자원 위치/실행 권한을 검증한다. Windows x64는 앱과 runtime 상대 경로, 공백/한글 설치 경로, 콘솔창 노출 여부, DLL 검색 경로, 사용자 권한을 검증한다. 서명·공증 인증서가 없는 개발 패키지는 서명 완료로 표시하지 않는다. 업데이트 채널은 후속이며 임의 자동 실행 다운로드를 기본 넣지 않는다.

각 저장소는 `main`(릴리스), `develop`(통합), `codex/feature/<topic>`(기능), `codex/release/<version>`(안정화), `codex/hotfix/<version>`(긴급 수정)으로 운용한다. 기능 worktree는 하나의 작업 책임에 대응한다. PR은 변경 요구 ID, 시험 ID, 실행 결과, 알려진 제한, docs 동기화를 포함한다. release는 main과 develop에 반영하고 tag를 남긴다. 하위 에이전트는 자신에게 할당된 worktree/범위에서만 수정하고 메인 에이전트가 API 충돌·의존 순서·통합을 조정한다.

공개 저장소 게시 전에는 추적 파일 목록·비밀·사용자 DB 데이터·기존 private 프로젝트 파일·무단 driver JAR 포함 여부를 검토한다. 사용자의 공개 게시 요청은 이미 작업 권한이며 반복 승인을 요구하지 않는다. 계정 연결 또는 권한이 실제로 없을 때만 필요한 사용자 조치를 구체적으로 알린다. 소스 공개, CI 통과, 패키지 실행, 정식 릴리스는 각각 별도 상태다.

## 13. 구현 작업 분해와 통합 순서

| Work package | 소유 책임 | 선행 | 산출물 | 검증 |
|---|---|---|---|---|
| W-01 | 메인: 계약/기획 총괄 | 1→2→3 | API/IPC 계약, 요구 추적, 검토 기록 | 전 항목 정합성 |
| W-02 | 라이브러리 agent | ADR-002/계약 | worker/Java bridge, typed values, cancel | T-01/T-05/T-08 |
| W-03 | 코어 agent | 계약 안정 | 세션/job state, transaction, metadata | T-02/T-03/T-09/T-14 |
| W-04 | 저장 agent | schema/secret 정책 | SQLite/OS store/redaction/migration | T-06/T-10/T-11/T-12 |
| W-05 | UI agent | P2 후보/코어 계약 | 연결/편집/그리드/키맵 | T-04/T-07/T-13/T-17 |
| W-06 | 통합/플랫폼 | W-02~W-05 | 실제 PostgreSQL E2E, CI, package | T-15/T-16 |
| W-07 | 메인 검토 | 각 산출물 | 1→2→3 비교, 수정 지시, 재시험 | 81개 원문 항목 전수 |
| W-08 | 게시/릴리스 | 공개 파일 검토 | 두 공개 repo, Gitflow, 상태 문서 | T-18 |

순서가 필요한 단계에서 agent를 병렬 실행해도 선행 완료를 생략하지 않는다. 독립적인 코드/시험은 worktree로 병렬 처리하되 UI의 임시 mock 시제품을 P0 실제 실행으로 보고하지 않는다. 메인 에이전트는 모든 통신·산출물 검토·수정 지시를 총괄하고 요구 ID 단위로 개발 이슈와 기획 이슈를 구분한다.

## 14. 완료 검토 양식

각 검토 회차에 `review-<date>-<iteration>.md`를 작성한다. 필드는 요구 ID, 기대 동작, 구현 위치, 시험 명령/환경, 실제 결과, 상태, 문제 분류(계획/개발/환경), 수정 지시, 재시험, 관련 커밋이다. 01의 전체 목표와 81개 원문 항목 → 이 상세 기획 → 03의 참고/정합성 순서로 비교한다. planning issue이면 01→02→03을 갱신하고 이전 시험의 유효성을 다시 평가한다. development issue이면 수정 branch를 만들어 구현/시험을 재수행한다.

모든 필수 항목이 증거로 통과하기 전에는 전체 완료를 선언하지 않는다. 환경·인증·실제 OS 장비 부족은 BLOCKED로 남기고 코드와 계획의 완료 상태를 따로 보고한다. 장기 작업 중에도 검증되지 않은 항목을 완료 처리하지 않는다.


## 추가 요구 상세화 — 2026-12-03, 단계 2

ADR-015: driver 등록과 제품 compatibility는 별개다. 프로필은 JAR 목록/hash·driver class·JDBC URL·user·공개 property·secret policy를 공통으로 가진다. PG 예제는 org.postgresql.Driver 및 jdbc:postgresql://host:5432/database, SQLite는 org.sqlite.JDBC 및 jdbc:sqlite:/absolute/path 또는 :memory:, Oracle은 oracle.jdbc.OracleDriver 및 jdbc:oracle:thin:@//host:1521/service를 제안한다. 예제를 선택할 때 URL/class만 명시적으로 변경하며 기존 암호를 새 대상에 자동전송하지 않는다. PG sslmode/sslrootcert는 PG에만 표시/전달하고 Oracle TCPS는 별도 URI와 지원 property/인증서 검증으로 처리한다. SQLite는 네트워크 TLS 상태를 표시하지 않는다.

ADR-016: JDBC metadata capability와 SQL dialect를 분리한다. schema가 없는 SQLite에서 schema 선택을 강요하지 않고 table metadata를 직접 요청할 수 있어야 한다. 식별자는 dialect-aware preview_sql로 인용한다. Oracle은 FETCH FIRST, PG/SQLite는 LIMIT을 사용하며 실제 parser/driver 실패는 명확히 표시한다. SQL*Plus 명령과 PL/SQL, document/graph query languages는 단일 SQL문 정책의 우회 경로로 사용하지 않는다. Generic JDBC를 등록할 수 있더라도 parser/metadata/driver 조합이 검증되지 않았으면 실험 상태로 표시한다.

ADR-017: SQL 복구는 실행 이력과 분리한 opt-in plaintext 저장이다. preferences의 recovery_enabled=false, retention_days=7이 기본이며 화면에 민감성/보존/삭제를 설명한다. editor 변경 revision과 1초 inactivity 또는 연속 입력 5초를 추적하고 dirty SQL만 background SQLite에 저장한다. 쓰기/삭제를 직렬화해 폐기 뒤 stale write가 복원되지 않게 한다. 복원은 title/sql/profile reference만 적용하고 session/transaction/query는 시작하지 않는다. 저장 실패는 탭을 유지하고 명시 파일 저장을 안내한다. 4 MiB/탭, 전체32 MiB/128탭 제한은 원문을 자동삭제하거나 잘라내는 근거가 아니다. 최초 dirty 상태에서 배너로 현재 복구 상태를 알린다.

ADR-018: System/Light/Dark는 저장된 preference로 복원하며 System일 때 OS appearance 변경을 따른다. SQL token, NULL, disabled action, error, selected cell, modal의 가독성을 native inspection으로 확인한다. 키맵 편집은 유효성/중복을 검사하고 명확한 재시작 적용 안내로 editor 내부 기본 바인딩을 손상하지 않는다.

실사용 안정성 우선순위: 연결→결과→metadata 실제 흐름, dirty/transaction/quit 보호, 마지막 다크 테마 확인 후 정밀 입력지연/RSS/강제종료 복구 시험. GUI thread는 JDBC·파일·SQLite·keyring 작업을 수행하지 않는다. 한 결과는 한 typed buffer만 보유하고 inspector/clipboard 복제는 명시 요청 시 bounded 값에만 수행한다. NoSQL/Graph 전용 UI는 향후 extension capability이고 일반 결과 그리드만으로 지원완료를 주장하지 않는다.


ADR-019. 앱 인스턴스가 각자의 초안을 소유한다. 각 프로세스가 임의 UUID로 만든 빈 잠금 파일을 운영체제에서 독점 잠금한다. 새 탭에는 소유자 UUID와 탭 UUID를 함께 할당한다. 새 앱은 살아 있는 프로세스의 초안을 건너뛰고 잠금이 해제된 프로세스의 초안만 SQLite 트랜잭션에서 새 ID로 이전한다. 이전 형식 ID도 같은 방법으로 한 번 복구한다. 앱이 강제 종료되면 운영체제가 잠금을 해제한다. 초안의 기본 저장 정책과 보존 기간은 ADR-017을 따른다.

ADR-020. Apache Cassandra 연결은 고급 JDBC 프로필과 CQL 중 JDBC가 반환하는 표 형식을 사용한다. 사용자는 full-bundle JAR과 데이터 센터를 지정한다. 일반 SQL과 겹치는 단일 CQL 문장을 검증하고 바인딩해서 전송한다. 드라이버가 수동 트랜잭션을 제공하지 않으면 해당 워크시트에서 Commit, Rollback, 수동 전환을 할 수 없도록 한다. 컬렉션, UDT 및 CQL batch의 편집은 별도 작업이다.

ADR-021 — SQL 저장은 tab별 pending 상태로 중복 시작을 막는다. save 중 Close는 탭을 유지하며 재시도를 안내한다. 로드/저장 시 SHA-256 content fingerprint를 보관하고 파일 작업은 background에서 전역 write mutex를 통해 직렬화한다. 임시 파일 write+flush 뒤 fingerprint를 다시 비교하고 rename한다. 외부 수정/stale tab/존재하는 다른 파일과 충돌하면 기존 파일을 덮어쓰지 않고 Save to another file/Keep editing을 제시한다. 파일 picker 취소나 오류도 pending을 해제하며 탭을 유지한다. 이 방식은 앱 내부 stale overwrite를 막고 일반 외부 편집 충돌을 탐지하나, 비교 직후 rename 직전의 다른 프로세스 경쟁을 모든 OS에서 원자적으로 차단한다고 보장하지 않는다. 읽기/쓰기 모두 20 MiB로 제한하며 잘린 SQL을 저장하지 않는다.

복구 checkpoint 보완: 1초 idle 또는 첫 미보존 수정 후 최대5초 중 먼저 도달한 조건으로 snapshot을 저장한다. 지속 입력으로 저장이 무기한 연기되지 않아야 하며, editor 자체 repaint와 dirty/recovery 상태 전환에 필요한 workspace repaint를 분리한다. 실패는 가시적으로 유지하고 새 편집 또는 사용자 명시 파일저장으로 복구한다.

활성 JDBC 세션 상한의 기본값은 4이며 설정에서 1–32로 바꿀 수 있다. 연결을 준비하는 탭과 테스트 연결도 한 자리를 사용한다. 상한에 도달하면 기존 워크시트를 유지하고 새 연결 동작에서 해제 또는 설정 변경을 안내한다. 상한을 낮추어도 이미 열린 세션의 거래는 보존한다.

장시간 편집 시험은 워크시트의 실제 text-input handler와 실제 JVM SQLite 세션을 이용한다. 워크시트의 SQL은 주기마다 결정론적으로 생성하고 전체 원문과 대조한다. 단일 프로세스에 한 worker를 유지하면서 결과 페이지, 조회 중인 탭, 초안 저장을 함께 관찰한다. 입력 핸들러 시간과 OS 표시 시간을 구분해 기록한다.

SQL 워크시트와 긴 셀을 읽는 편집기는 기본적으로 줄을 접지 않고 가로 스크롤한다. 긴 줄의 글자를 입력할 때마다 화면 폭에 맞춰 전체 줄을 다시 나누는 비용을 피한다. 실제 줄바꿈 문자와 저장되는 SQL은 보존한다.

파일을 처음 만들 때는 기존 경로를 덮을 수 없는 생성 연산을 사용한다. 기존 파일은 최종 링크 대상을 확인하고 동일 디렉터리 임시 파일에 기록한다. 기존 POSIX 권한 비트와 Windows DACL은 플랫폼의 교체 규약으로 유지한다. 읽기 전용이거나 같은 inode에 다른 하드 링크가 있어 교체로 파일 관계가 달라지면 원본을 유지하고 다른 파일에 저장할 수 있게 안내한다.

PostgreSQL 확인은 프로필을 저장하는 로컬 저장소에서 실제로 시작한다. 입력된 비밀번호는 저장하지 않고 워크시트 연결 확인 단계에서만 전달한다. 네이티브 화면의 SQL 선택·결과·상태·취소와 실제 DB 값이 일치해야 한다.

### T-23 구현·시험 상세화 — 단계 2

실 SQLite 질의로 80개 정수 열과 1,300행을 만들고 page_rows=200, row_limit=1,000으로 다섯 페이지를 읽는다. 실제 DataTable의 visible rows/columns 범위가 전체보다 작고, scroll_to_row/col 또는 공용 scroll/key event 후 목표 범위로 이동했는지 확인한다. 화면 밖 (예: row 900, col 70)의 값은 원래 SQL 산식과 일치해야 한다. 기본 선택은 정상 table selection API와 키 이벤트를 사용하며 mock buffer를 주입하지 않는다.

별도 SELECT는 NULL, 빈 문자열, 12,000자 문자열, 정확한 정수, 한글을 반환한다. table cell label의 bounded preview와 원래 typed value를 대조하고, Inspector를 정상 controller로 열어 readonly Editor가 전달된 전체 값을 보존하는지 확인한다. Inspector 첫 표시에는 그 editor를 한 번만 focus하여 키보드 읽기/찾기가 가능하게 한다. 다시 그릴 때 focus를 빼앗지 않는다.

행 cap 도달 시 buffer limited=true, has_more=false, status의 limit 안내와 추가 fetch 차단을 함께 검증한다. 실제 view frame을 준비하여 렌더 경로까지 지나가되 픽셀 글자/대비를 자동 검증했다고 표현하지 않는다. clipboard 셀/행 복사와 실제 내용 확인은 GitHub hosted CI에만 한정하고 로컬에서는 모두 건너뛴다. 결과 데이터 fixture는 비민감 문자열만 사용하며 사용자의 기존 clipboard를 백업 명목으로 읽는 일도 하지 않는다.

T-23 캡처 상세: 별도 integration helper가 macOS owner-PID로 찾은 window ID에 `screencapture -l`을 적용하고, Windows는 EnumWindows의 PID/창 제목/가시성을 확인한 HWND만 PrintWindow로 저장한다. 앱 제품 소스에 screenshot API나 test mode를 추가하지 않는다. 두 파일은 synthetic SQLite 결과·explorer가 있는 Light/Dark 상태에서 생성하며 검토 전에는 pixel/대비 PASS로 표시하지 않는다.

실제 화면 검수 수정: 하단에는 현재 탭의 프로필명과 dialect 설명을 표시한다. JDBC metadata product 필드가 계약에 없으므로 검증된 DB product라는 표시는 하지 않는다. 첫 프로필 생성은 빈 sidebar의 New connection 주 액션으로 노출하고 검색만 비었을 때 No matching connections를 표시한다. 상태/행동에 기여하지 않는 반복 홍보 문구는 제거한다.

DB Workbench 고유 아이콘은 두 플랫폼의 파일 관리자, Dock과 작업 표시줄에서 앱을 식별한다. 동일한 투명 PNG에서 ICNS와 여러 크기의 ICO를 만든다.

T-25는 같은 Git 리비전의 제품 컨트롤러를 포함한 네이티브 GUI 시험 실행 파일과 추출된 앱 패키지의 런타임을 연결한다. CI가 별도로 실제 배포 실행 파일의 버전과 앱 리소스 인벤토리를 확인한다. SQLite 시험이 만든 작업 공간과 PostgreSQL의 일시 시험 암호를 분리하고, 릴리스 자산에는 앱 ZIP과 외부 체크섬만 게시한다.

T-21 기존 파일 저장은 동일 사용자 프로세스들 사이에서도 원본 파일 핸들을 교체 완료까지 예약한다. 탭이 기억하는 SHA와 디스크 내용을 다시 대조한다. macOS는 파일 잠금, Windows는 SQL 최대 크기 바깥의 한 바이트를 예약해 일반 편집기의 읽기를 방해하지 않는다. 새 파일은 기존의 덮어쓰기 없는 원자적 생성 경로를 사용한다. 다른 편집기와의 검출은 최종 SHA 확인 직전까지의 변경을 대상으로 한다.

닫기 원자성 수정: SQL 변경 확인과 DB 트랜잭션 확인은 별개 단계다. 복구초안 삭제는 실제 탭 제거가 확정된 시점에만 큐잉한다. busy로 닫기 거부, 트랜잭션 확인 취소, rollback/commit/close 실패는 초안을 삭제하지 않는다. 명시 SQL 파일 저장 성공은 파일에 복사본이 있으므로 별도 초안 정리 정책을 유지한다.

비동기 닫기 승인에는 현재 SQL revision을 함께 기록한다. worker 종료까지 SQL revision이 바뀌면 연결 정리는 마치되 탭 제거와 복구초안 삭제를 취소한다. SQL은 계속 편집 가능하며 새 변경을 버리려면 다시 명시 닫기 확인을 거쳐야 한다.

로컬 저장소의 쓰기 실패를 사용자 입력 revision의 성공으로 처리하지 않는다. 열린 탭은 수정본을 유지하고 5초 뒤 새 체크포인트를 시도한다. 크기 제한과 같은 입력 검증 오류는 내용이 달라진 뒤 다시 시도한다. 삭제 대기 중인 탭 ID는 실제 삭제 성공 뒤에만 지운다. 영구적인 저장 실패 중 종료를 요청하면 기존 초안이 디스크에 남을 수 있음을 알리고 종료를 선택할 수 있게 한다.

macOS 앱은 패키징 마지막에 인증서 없는 ad hoc 서명으로 Info.plist·아이콘·리소스를 함께 봉인한다. 그 후 모든 앱 파일의 SHA-256을 계산해 ZIP 안의 앱 옆에 manifest를 둔다. 이 순서로 서명과 인벤토리 사이의 자기 참조를 피한다. 원래 런타임의 공급사 서명은 그대로 검사한다.

좁은 창에서는 SQL toolbar가 여러 줄로 감싸지며 고정 높이로 버튼을 잘라내지 않는다. TitleBar 공식 window options를 제품과 native fixture에 동일 적용하고 Windows window_control_area와 macOS native close는 기존 on_window_should_close → request_quit 확인 흐름을 유지한다. SQLite에는 Local file/In-memory를 표시하며 TLS는 네트워크 설정에만 붙인다. 공개 화면 예시는 테스트 전용 합성 데이터의 다중 행 JOIN/집계 실제 결과를 사용한다.

최소 창 900×640에서도 결과 pane은 최소180px을 보장하며 SQL editor 최소140px과 함께 줄어든 공간을 나눈다. 검증 fixture의 최소 창 옵션도 제품과 같아야 하며, hosted 가시 범위가 비면 실제 geometry/창 캡처로 조사하고 검사 합격으로 전환하지 않는다.

## Oracle 인스턴스 지정

Oracle 기본 연결에서 Service name 또는 SID를 고른다. 기존 서비스 이름 프로필은 이전과 같은 값을 보여 준다. TCP의 SID는 `jdbc:oracle:thin:@host:port:SID`로 저장한다. 저장된 URL만으로 다시 열 때의 선택을 복원하며 자격 증명은 전용 필드에서 전달한다. 이번 버전의 TCPS는 서비스 이름을 사용한다. 전송 방식은 사용자가 직접 선택하며, SID를 고르는 동작으로 암호화된 연결이 TCP로 바뀌지 않는다.

## 저장·재접속과 SQL 실행

연결 테스트는 작성 중인 비밀번호를 저장까지 보존한다. 저장 정책에 따라 OS 저장소·메모리·매번 입력을 적용한다. 이미 저장된 연결은 해당 계정의 자격 증명을 먼저 조회하며, 항목 부재와 운영체제 접근 실패를 구분한다. SQL의 종결 구분자는 JDBC에 전달하는 복사본에서 처리한다. 문자열, 주석, 복합 문장 내부 기호와 바인딩 위치를 보존하고 기존 단일 문장 검증을 적용한다.

## Windows 설치 프로그램

MSI는 검증된 Windows 포터블 배포본을 Program Files에 설치한다. 고정 UpgradeCode와 숫자 ProductVersion으로 Windows Installer가 대체 설치를 처리한다. DB 프로필과 SQL 파일은 설치 대상에 포함하지 않는다.

대화형 설치의 완료 화면은 사용자가 닫는다. 무인 설치는 기존 명령줄 동작을 유지한다.

## 드라이버 위치를 변경한 연결

JAR의 등록 경로와 저장된 비밀번호를 찾는 데 쓰는 경로를 구분한다. 같은 프로필에서 JDBC URL, 사용자, 드라이버 클래스, 접속 속성, 순서가 있는 JAR 해시 목록, 비밀번호 저장 정책이 같으면 기존 키를 유지한다. 이전 버전에서 등록한 키체인 항목도 새 경로로 복사할 필요가 없다. JDBC는 새 경로의 JAR을 열기 전에 다시 해시를 검증한다.

## DBMS별 JDBC 드라이버 구성

연결을 만들 때 먼저 DBMS를 선택한다. 해당 DBMS에 기본 드라이버가 있으면 그 구성을 제안한다. 사용자는 같은 DBMS에 등록한 다른 버전을 지정하거나 직접 JAR을 등록할 수 있다. 연결은 선택한 구성을 기억하므로 나중에 기본값을 바꿔도 원래 버전을 사용한다.

드라이버 관리 화면에서 DBMS, 구분할 이름, JDBC 클래스와 순서가 있는 JAR 목록을 설정한다. 같은 파일을 한 번만 등록해 여러 연결에서 재사용한다. 경로와 해시를 보관하고, 접속 시 파일을 확인한다. DB 주소, 사용자, 비밀번호, TLS 설정은 각 연결에서 관리한다. 호환성이 입증된 DB 버전은 기존 호환성 표를 따른다.

공유 구성을 편집하면 그 구성을 참조하는 연결에서 다음 접속부터 변경 사항을 사용한다. 이미 열려 있는 트랜잭션은 기존 세션에서 계속 진행한다. 다른 JAR 버전으로 접속해야 하는 연결에는 별도의 구성을 지정할 수 있다. 한 연결의 편집이 다른 연결의 버전을 조용히 바꾸는 일을 방지한다.

기존 연결을 이전할 때는 DBMS, 드라이버 클래스, 순서가 있는 JAR 경로 및 저장된 해시가 일치하는 경우에만 같은 구성으로 묶는다. 서로 다른 드라이버는 별도로 유지한다. 이전은 로컬 설정으로만 처리하므로 DB 접속이나 JAR 다운로드가 필요하지 않다. 같은 파일을 옮긴 연결에는 이전 버전의 키체인 항목을 그대로 사용한다.

## 후속 IDE 기능의 작업 흐름

사용자는 현재 문장의 실행 범위를 확인하고, 비동기로 확보한 스키마 정보에서 완성과 정의 이동을 사용하며, 전체 결과를 파일로 저장할 수 있어야 한다. 실행 범위 표시와 방언 검증, 연결별 메타데이터 캐시, 페이지 단위 내보내기를 각각 선행 조건으로 둔다. 그리드 편집과 구조 변경은 대상 행 식별과 충돌 처리 설계 후 진행한다. 각 후보의 범위와 시험은 [4개 클라이언트 비교](CLIENT-COMPARISON.ko.md)에 정리했다.
