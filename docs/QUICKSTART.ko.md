# 첫 SQL 워크시트

배포 패키지는 JDBC를 실행할 Java 런타임을 포함한다. 접속할 DB에서 배포하는 JDBC JAR을 별도로 준비한다. JDBC JAR은 사용자의 계정 권한으로 실행되므로 신뢰하는 배포처의 파일을 선택한다.

## 설치

macOS에서는 앱을 Applications 폴더로 옮긴다. Windows x64에서는 릴리스의 MSI를 실행하면 Program Files 아래에 설치되고 시작 메뉴에 DB Workbench가 추가된다. 이 미리보기의 MSI는 배포자 서명이 없어 설치 시 Windows가 알 수 없는 게시자로 표시할 수 있다. 포터블 ZIP은 `C:\Apps\DBWorkbench`처럼 영문으로 된 전체 경로에 압축을 푼다. 번들 Java 17의 실행기가 설치 경로의 한글을 읽는 단계에서 실패하기 때문이다. 한글 Windows 사용자 이름, DB 파일, 드라이버 JAR 및 워크시트 파일은 그대로 사용할 수 있다.

공개 릴리스의 `SHA256SUMS`와 내려받은 MSI 또는 ZIP의 SHA-256을 대조할 수 있다. macOS는 `shasum -a 256 파일명.zip`, Windows PowerShell은 `Get-FileHash 파일명.zip -Algorithm SHA256`을 사용한다. Mac 미리보기에는 앱 파일 무결성을 확인하는 ad hoc 서명이 있고, Apple Developer ID·공증과 Windows 배포자 서명은 없다. macOS에서 개발자를 확인할 수 없다는 메시지가 표시될 때의 운영체제 절차는 Apple 안내에서 확인할 수 있다. [Apple의 Mac 앱 열기 안내](https://support.apple.com/ko-kr/102445)

## DBMS별 JDBC 드라이버 관리

**Connections → Drivers… → Register driver**에서 이름(예: `Oracle ojdbc17`), DBMS(`oracle`), JDBC 클래스(`oracle.jdbc.OracleDriver`)를 입력한다. **Choose files…**로 로컬 JAR을 선택한 다음 **Save driver**를 누른다. 의존 JAR이 있다면 한 줄에 하나씩 필요한 순서대로 등록한다.

- 처음 등록한 드라이버가 그 DBMS의 기본값이 된다. 새 연결에서 Oracle을 선택하면 이 드라이버를 사용한다. 여러 버전을 함께 쓰려면 다른 이름으로 등록하고 연결에서 필요한 버전을 선택한다.
- 공통 파일을 옮겼다면 **Drivers… → Edit**에서 해당 정의의 JAR 경로를 바꾼다. 관리 화면에 표시된 연결들이 다음 접속부터 새 경로를 사용한다. 열린 세션과 진행 중인 트랜잭션은 그대로 이어진다. Windows에서는 열린 JDBC 세션이 원본 JAR을 잠글 수 있다. 새 위치에 먼저 복사해 경로를 수정하고, 해당 JAR을 쓰던 세션을 모두 닫은 뒤 원본을 지운다.
- 기본 드라이버를 바꿔도 기존 연결은 자신이 선택한 버전을 사용한다. 기존 프로필은 업그레이드하면서 자동으로 연결되며 서로 다른 클래스·경로·파일 순서를 쓰던 구성은 별도로 유지된다. 사용 중인 정의를 삭제하려면 먼저 해당 연결을 다른 드라이버로 전환한다.

## SQLite로 시작하기

1. Connections 옆의 **+**를 누르고 SQLite를 선택한다.
2. 등록한 SQLite 드라이버를 선택한다. 처음이라면 [Xerial SQLite JDBC](https://github.com/xerial/sqlite-jdbc/releases)의 JAR을 등록한다. 드라이버 클래스는 `org.sqlite.JDBC`다.
3. 서버 없이 시험하려면 JDBC URL에 `jdbc:sqlite::memory:`를 입력한다. 파일로 남기려면 `jdbc:sqlite:` 뒤에 데이터베이스 파일의 절대 경로를 입력한다.
4. **Test connection**으로 확인하고 프로필을 저장한 뒤 워크시트에서 **Connect**를 누른다.
5. `SELECT 1 AS answer, '안녕하세요' AS message`를 입력하고 macOS에서 **⌘ Enter**, Windows에서 **Ctrl Enter**를 누른다. 결과표에서 열 이름과 첫 행을 확인한다.

각 탭은 독립된 DB 연결을 사용한다. SQLite 메모리 DB에서 테스트 연결을 닫거나 새 탭을 열면 별개의 메모리 DB를 사용하게 된다. 같은 데이터를 여러 탭에서 보려면 파일 DB를 사용한다.

## 서버 연결 예시

| 대상 | 드라이버 클래스 | URL 예시 |
|---|---|---|
| PostgreSQL | `org.postgresql.Driver` | `jdbc:postgresql://db.example:5432/app` |
| Oracle 서비스 이름 | `oracle.jdbc.OracleDriver` | `jdbc:oracle:thin:@//db.example:1521/service` |
| Oracle SID (TCP) | `oracle.jdbc.OracleDriver` | `jdbc:oracle:thin:@db.example:1521:ORCL` |
| Oracle TCPS | `oracle.jdbc.OracleDriver` | `jdbc:oracle:thin:@tcps://db.example:2484/service` |
| Cassandra JDBC full bundle | `com.ing.data.cassandra.jdbc.CassandraDriver` | `jdbc:cassandra://localhost:9042/workbench?localdatacenter=datacenter1` |
| Neo4j JDBC full bundle | `org.neo4j.jdbc.Neo4jDriver` | `jdbc:neo4j://localhost:7687?enableSQLTranslation=true` |

사용자명과 비밀번호는 전용 필드에 입력한다. 추가 창에서 연결 테스트를 해도 입력한 비밀번호는 마스킹된 채 남는다. **Remember password → OS secure store**로 저장하면 다음 접속에서 키체인이나 Windows 자격 증명 관리자의 값을 사용한다. 이전 버전에서 값이 저장되지 않았다면 연결을 편집해 한 번 입력하고 저장한다. PostgreSQL 기본 TLS 모드는 `verify-full`이다. 사설 인증기관을 쓰면 프로필에서 CA 파일 경로를 지정한다. 호스트명은 인증서에 등록된 이름과 일치해야 한다.

같은 JAR 파일을 다른 폴더로 옮겼다면 **Connections → Drivers… → Edit**에서 공유 JAR 경로를 바꾼다. 비밀번호 칸을 비워 둔 채 테스트하고 저장해도 기존 비밀번호를 사용한다. 드라이버 파일의 내용이나 로딩 순서, DB 접속 대상 또는 사용자가 바뀌면 새 자격 증명을 입력한다.

인스턴스 SID를 받았다면 **Oracle → Basic connection → SID**를 선택하고 호스트·포트·SID를 입력한 뒤 **Test connection**을 누른다. 고급 URL에 위 SID 예시를 직접 입력해도 된다. 특정 PDB에 접속할 때는 해당 PDB의 서비스 이름을 선택한다.

Oracle TCPS에서는 인증서와 일치하는 호스트 이름과 서비스 이름을 쓴다. 사설 CA라면 **Oracle TCPS · local CA PEM file**에 접근 가능한 절대 경로를 지정한다. 워크시트에 `SELECT 1 FROM dual`을 입력해 확인할 수 있다.

Cassandra에서는 URL의 `workbench`를 기존 keyspace 이름으로, `datacenter1`을 서버의 로컬 데이터센터 이름으로 바꾼다. 연결 후 `SELECT release_version FROM system.local`로 서버 버전을 확인한다. 실서버에서 검증한 범위는 스칼라 CQL 조회·바인딩·페이지 읽기다. 수동 거래는 지원하지 않는다. [ING Cassandra JDBC 드라이버](https://github.com/ing-bank/cassandra-jdbc-wrapper) · [실제 버전 및 검증 범위](https://github.com/goeo1066/jdbc-for-rust/blob/develop/docs/CASSANDRA.md)

Neo4j의 SQL 변환은 full bundle 드라이버에서 사용한다. `SELECT 1 AS value`로 연결을 확인할 수 있다. 현재 검증 대상은 스칼라 결과와 표 형태의 메타데이터다. Cypher 편집과 그래프 시각화는 후속 범위다. 드라이버는 [pgJDBC](https://jdbc.postgresql.org/download/), [Oracle JDBC](https://www.oracle.com/database/technologies/appdev/jdbc-downloads.html), [Neo4j JDBC](https://neo4j.com/docs/jdbc-manual/current/)에서 확인한다.

## 실행·취소·복구

`SELECT 1 FROM dual;`처럼 단일 SQL 문장을 세미콜론으로 끝내도 된다. DB Workbench는 실행할 복사본에서 마지막 구분자를 제거하고 워크시트 및 SQL 파일에 작성한 원문을 유지한다.

- 여러 문장을 편집한 경우 실행할 문장을 선택한다. 앱은 한 번에 단일 문장을 제출한다. 실행 중인 탭과 그 탭에 연결된 프로필을 확인할 수 있다.
- 결과 셀을 클릭하고 **Ctrl+C**를 누르면 해당 값을 복사한다. macOS에서는 **⌘C**도 사용할 수 있다. 셀 안의 탭·줄바꿈·따옴표는 그대로 복사되고, 행이나 열을 선택하면 TSV로 복사된다.
- 트랜잭션을 지원하는 연결은 새 탭과 재접속 때마다 수동 커밋으로 시작한다. Auto로 전환하면 그 세션에만 적용된다. 트랜잭션을 지원하지 않는 드라이버는 **Auto only**로 표시된다. **Commit**은 변경 사항을 확정하고 **Rollback**은 보류 중인 변경을 되돌린다. Oracle에서 DDL은 DB 자체의 암묵적 커밋을 일으킬 수 있다. 연결이 끊겨 쓰기 결과가 불확실하면 다른 세션에서 확인한다.
- **Cancel**을 누르면 드라이버에 취소 요청을 보낸다. 실제 완료 상태를 확인한 뒤 다음 SQL을 실행한다. 응답하지 않는 세션을 종료해도 편집기의 SQL은 유지된다.
- **⌘ S** 또는 **Ctrl S**로 SQL을 파일에 저장한다. Settings에서 SQL 초안 복구를 켜면 로컬에 평문 SQL을 보관한다. 기본 보존 기간은 7일이며, 복구된 탭은 연결을 끊은 상태로 열린다. 암호와 쿼리 결과는 초안에 저장하지 않는다.
- Settings에서 System, Light, Dark를 선택할 수 있다. **⌘ ⇧ A** 또는 **Ctrl Shift A**로 명령을 찾고 키맵을 확인한다.

DB별 검증 상태와 OS 수동 검증 범위는 [기능 검수표](04-acceptance-review.md)와 [플랫폼 검증표](PLATFORM-VALIDATION.md)에 기록한다.

## 여러 위치의 SQL을 함께 편집하기

같은 이름의 열이나 별칭을 바꾸려면 SQL 편집기에서 첫 항목을 선택하고 macOS에서는 **Ctrl+G**, Windows에서는 **Alt+J**로 다음 일치 항목을 추가한다. 임의 위치에는 **Option+Shift+클릭** 또는 **Alt+Shift+클릭**으로 커서를 둔다. 한 번의 Undo가 모든 커서에 적용한 마지막 편집을 되돌린다. **Esc**로 커서를 하나로 줄인 뒤 SQL을 실행한다.

## 테이블 셀을 수정하고 확정하기

1. 탐색기에서 테이블의 **Open data**를 선택한다. 전체 기본키와 편집 가능한 타입을 확인한 행에서 **F2** 또는 더블클릭으로 셀을 연다.
2. 값을 입력하고 **Keep draft**로 보관한다. **Shift+Enter**로 줄을 추가할 수 있다. **Set NULL**은 SQL NULL을, **Set empty text**는 빈 문자열을 지정한다. 이 단계의 변경은 탭의 메모리에만 있다.
3. **Apply**로 수정한 행을 같은 워크시트 트랜잭션에 반영한다. 다른 세션에서 같은 셀을 먼저 바꾸면 초안은 남고 충돌이 표시된다. **Edit cell**에서 원본·입력값·다시 읽은 값을 대조할 수 있다.
4. 다른 세션에도 변경을 확정하려면 **Commit**을 누른다. **Rollback**은 이 워크시트에서 실행한 다른 미커밋 SQL까지 되돌린다. 여러 행을 한 번에 Apply했을 때 한 행이 실패하면 그 묶음만 취소된다.

일반 SELECT 결과와 뷰는 조회할 수 있다. 기본키·생성 열·LOB 등은 이 버전의 편집 대상에서 제외된다. 원문 SQL과 달리 미전송 셀 초안은 앱 재시작 시 복원되지 않는다.

## Oracle 루틴의 SYS_REFCURSOR 보기

Oracle 워크시트에서 **Call routine…**을 연다. 프로시저 이름 또는 반환형이 SYS_REFCURSOR인 함수를 입력하고, 선언 순서에 맞춰 IN과 OUT 인수를 추가한다. 인용하지 않은 이름은 대문자로 해석하며 대소문자를 유지하려면 큰따옴표를 사용한다. **Review call…**에서 서명을 확인한 뒤 **Run once**를 누른다.

**Return** 또는 **OUT** 탭을 선택해 값을 확인한다. 커서는 **Next page**로 이어 읽고, **Close cursor**로 해당 결과만 닫는다. NULL 커서와 열이 있는 빈 결과는 각각 구분해 표시한다. **Close results**는 모든 결과를 닫고 SQL 편집기로 돌아간다. Manual에서 정상 완료한 루틴은 내부적으로 COMMIT을 수행했을 수 있다. 남은 작업을 Commit 또는 Rollback한 뒤 SQL을 계속 실행한다. 네트워크 단절로 실행 결과가 불명이면 다른 세션에서 확인한다.

첫 버전은 직접 이름을 지정할 수 있는 Oracle 루틴을 대상으로 한다. 같은 이름으로 오버로드된 루틴과 동의어, SQL*Plus 스크립트, SELECT 열에 중첩된 커서는 이 호출 화면의 지원 범위 밖이다.
