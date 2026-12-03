# 데이터베이스 IDE 기능 비교와 개발 우선순위

2026-12-03 기준으로 DataGrip 데스크톱, DBeaver 데스크톱, Oracle SQL Developer 데스크톱 24.3, Postico 2를 조사했다. DB Workbench의 출발점은 공개판 `v0.1.0-alpha.5`다. DBMS별 드라이버 변경은 별도 행에 표시했다. 이 문서의 우선순위는 다음 개발을 위한 제안이다.

## 어떤 제품에서 무엇을 배울 것인가

| 제품 | 실제로 참고할 작업 흐름 | DB Workbench에 적용할 판단 |
|---|---|---|
| DataGrip | 콘솔에서 SQL을 선택해 실행하고, 식별자에서 정의로 이동하며, 같은 키맵에서 명령을 찾는다. 데이터 소스는 독립된 드라이버 정의를 참조한다. | 실행 범위와 현재 연결을 눈에 보이게 한다. 자동완성과 정의 이동은 같은 메타데이터 캐시를 사용한다. 포커스가 편집기인지 결과표인지에 따라 복사 대상을 결정한다. [키맵](https://www.jetbrains.com/help/datagrip/mastering-keyboard-shortcuts.html) · [드라이버](https://www.jetbrains.com/help/datagrip/data-sources-and-drivers-dialog.html) · [자동완성](https://www.jetbrains.com/help/datagrip/auto-completing-code.html) |
| DBeaver | Driver Manager에서 JAR과 의존 라이브러리를 한 번 설정한다. Navigator에서 객체를 열고 Data Editor에서 페이지, 값, 필터를 다룬다. 별도 마법사에서 대량 데이터를 옮긴다. | 연결 편집 첫 화면은 접속 주소·계정·드라이버 선택에 집중한다. 라이브러리 순서, 대량 전송 등 빈도가 낮은 작업은 전용 화면에서 수행한다. [Driver Manager](https://dbeaver.com/docs/dbeaver/Driver-Manager/) · [Data Editor](https://dbeaver.com/docs/dbeaver/Data-Editor/) · [데이터 전송](https://dbeaver.com/docs/dbeaver/Data-transfer/) |
| Oracle SQL Developer | Worksheet에서 문장 실행과 스크립트 실행의 결과를 구분한다. Explain Plan, Autotrace, DBMS Output 및 PL/SQL 컴파일·디버그는 Oracle 작업에 각각 다른 정보를 준다. | Oracle에서 단일 SQL과 PL/SQL 블록의 경계를 별도로 다룬다. 추정 계획과 실제 실행 통계는 다른 명령으로 제공해야 한다. 전용 기능은 서버 권한과 버전을 함께 표시한다. [데스크톱 사용 설명서, §§2.7–2.8](https://docs.oracle.com/en/database/oracle/sql-developer/24.3/rptug/sql-developer-concepts-usage.html) |
| Postico 2 | 서버를 검색하고 테이블을 클릭하면 데이터가 보인다. 한 행의 자세한 값과 외래 키를 확인하고, 구조 화면에서 DDL을 검토할 수 있다. SQL 파일은 외부 편집기와 함께 사용할 수 있다. | 테이블 미리보기와 셀 검사기는 한 동작으로 접근하게 한다. 파일이 외부에서 바뀐 경우 저장 전에 충돌을 다룬다. PostgreSQL 전용 UX를 Oracle이나 Windows 지원의 근거로 삼을 수는 없다. [제품 기능](https://eggerapps.at/postico2/) · [DDL 보기](https://eggerapps.at/postico2/documentation/index.html) |

## 작업별 기능 목록

표의 ‘미확인’은 해당 제품의 조사 문서에서 그 동작을 확인하지 못했다는 뜻이다. DBeaver 열은 데스크톱 제품군을 대상으로 하며, Enterprise·Ultimate 전용이라고 명시된 기능은 표시했다. 아래 행들은 같은 이름의 기능이라도 실제 동작이 다를 수 있는 부분을 비교한다. [DBeaver 에디션](https://dbeaver.com/edition/) · [Oracle 데스크톱 24.3](https://docs.oracle.com/en/database/oracle/sql-developer/24.3/rptug/sql-developer-concepts-usage.html) · [Postico 2 매뉴얼](https://eggerapps.at/postico2/documentation/index.html)

| 작업 | DataGrip | DBeaver | Oracle SQL Developer | Postico 2 | DB Workbench 공개판과 차이 |
|---|---|---|---|---|---|
| 1. 드라이버 등록과 버전 선택 | 데이터 소스와 드라이버 분리 | 클래스·로컬 라이브러리·버전 관리 | Oracle 접속 기본 제공, 타사 JDBC 환경설정 | PostgreSQL 계열 내장 접속 | alpha.5는 연결별 경로. 후속 변경에서 DBMS별 기본값·이름 붙인 버전·연결 고정 |
| 2. 연결 찾기와 환경 식별 | Database Explorer에서 데이터 소스 선택 | Navigator에서 프로젝트·연결 탐색 | Connections 트리와 Worksheet 연결 선택 | 서버 검색·중첩 그룹 | 이름 검색과 탭의 DB·계정 표시 제공. 운영/개발 표시와 그룹은 후보 |
| 3. 네트워크와 로그인 | SSH/SSL 설정, 저장 정책 | SSH·SSL·프록시·인증 설정 | Basic/TNS 등 Oracle 유형, SSH 연결 | SSL·SSH 및 읽기 전용 연결 | PostgreSQL 인증서 검증, Oracle SID/서비스/TCPS, OS 비밀번호 저장 제공. SSH 터널 UI는 후속 |
| 4. 객체 탐색 | 선택한 스키마를 조사하고 트리 탐색 | 메타데이터 트리와 객체 편집기 | 테이블·뷰·패키지 등 Oracle 객체 | 테이블 사이드바와 구조 화면 | 카탈로그·스키마·테이블·열·키 탐색. 전체 객체 검색과 패키지 소스 탐색은 후속 |
| 5. SQL 입력 보조 | 스키마 기반 완성·검사·리팩터링 | SQL Assist·템플릿·포맷터 | Code Insight·스니펫 | Tab 완성·pgFormatter | 구문 강조·찾기·실행 취소 제공. 스키마 완성·정의 이동·포맷터는 후속 |
| 6. 키보드 중심 작업 | Find Action·OS별 키맵·재지정 | 단축키 설정 | 단축키 환경설정 | macOS 단축키 | 실행·명령 검색·탭·파일·포커스별 복사 제공. 객체 정의 이동은 후속 |
| 7. 실행 범위 | 선택·현재 문장·콘솔 실행 | 문장 실행과 스크립트 실행 분리 | Run Statement와 Run Script | 현재 문장 또는 선택 문장 묶음 실행 | 선택 또는 단일 SQL 제출. 여러 문장의 커서 판별, 스크립트 결과 및 PL/SQL 블록은 별도 설계 필요 |
| 8. 결과 그리드와 값 복사 | 테이블/결과와 별도 값 편집기 | 결과 페이지·값 패널 | Query Result 그리드 | 행 상세·여러 복사 형식 | 페이지 읽기, 셀 원문 복사, 행/열 TSV, Inspector 제공. NULL·빈 값의 파일 왕복은 별도 과제 |
| 9. 찾기·필터·정렬 | 테이블 데이터 필터·정렬 | 필터·정렬과 결과 탐색 | 테이블 Data 탭 필터·정렬 | 테이블 필터·검색 | 탐색기 객체 필터 제공. 결과의 서버 측 필터·정렬 UI는 후속 |
| 10. 행 추가·수정·삭제 | 데이터 편집 후 제출 | Data Editor의 편집·저장 | 테이블 데이터 탭에서 변경 | 행 편집·외래 키 선택 | 결과표는 읽기 전용. 수동 SQL로 DML 실행 가능. 키 식별·변경 SQL 미리보기·충돌 검출 필요 |
| 11. 트랜잭션·재연결 | 콘솔의 자동/수동 커밋 모드 | Auto/Manual/Smart Commit | Worksheet Commit/Rollback, Oracle DDL 의미 | 선택한 여러 문장은 암묵적 거래로 실행 | 탭별 세션, 미완료 거래 확인, 결과 불명 처리 제공. 자동 재실행을 피하고 DB별 의미를 검증 |
| 12. 실행 이력·초안·파일 | 실행 이력과 로컬 파일 이력/복구 | Query Manager와 저장 SQL 스크립트 | SQL History와 Worksheet 파일 | 다중 SQL 파일·자동 저장 | 파일 저장·충돌 확인·선택적 초안 복구 제공. 검색 가능한 실행 이력은 후속. 두 종류의 기록은 보존 목적이 다름 |
| 13. 쿼리 계획과 진단 | 추정/실행 계획과 트리 | DB별 실행 계획 뷰 | Explain Plan·Autotrace·DBMS Output | SQL로 EXPLAIN 실행, 전용 계획 뷰 미확인 | SQL 결과 그리드에서 DB가 반환한 계획 텍스트 조회 가능. 전용 계획 수집·시각화는 후속 |
| 14. 결과 내보내기·가져오기 | 표·쿼리 결과 추출 형식, 파일 가져오기 | Data Transfer 마법사 | Export/Import Data 마법사 | CSV 매핑 미리보기·파일 내보내기·Copy Special | 현재 선택 영역 복사 제공. 전체 결과 스트리밍 CSV, 구분자·NULL 정책·취소·가져오기는 후속 |
| 15. 구조 조회와 변경 | 객체 DDL 보기·생성·수정 | Object Editor와 SQL 생성 | 객체 DDL 및 객체별 편집 | 열·제약·인덱스 통합 편집, DDL 보기 | 기본 메타데이터와 수동 DDL 실행 가능. 원본 DDL 보기·변경 전 차이 보기는 후속 |
| 16. 관계도와 스키마 비교 | DB 다이어그램과 마이그레이션 차이 | ER 다이어그램. 전체 Schema/Data Compare는 Enterprise·Ultimate | Data Modeler·Database Diff | 테이블 DDL 보기. 전체 스키마 비교 미확인 | 외래 키 목록이 출발점. ERD·스키마 비교·마이그레이션 생성은 후속 |
| 17. DB 고유 언어와 객체 | DB별 SQL 방언, MongoDB 쿼리 지원 | 제품/DB별 NoSQL·전용 편집기 | PL/SQL 소스·디버거, Oracle 그래프 도구 | PostgreSQL 함수·프로시저 편집 | Neo4j JDBC 스칼라 SQL 변환·Cassandra CQL 일부 검증. 그래프 시각화·문서 편집·PL/SQL 디버거는 후속 |
| 18. 운영 도구 | 데이터 소스·세션 관련 도구 | Session Manager·잠금·네이티브 백업/복원 | DBA 탐색기·스케줄러·보고서 | 운영 관리자 도구 범위 미확인 | 자신의 작업 취소·세션 해제 제공. 서버 전체 세션/잠금/작업 관리는 후속 |

연결·탐색·거래 행의 근거는 제품의 세부 매뉴얼에 있다. [DataGrip 연결 옵션](https://www.jetbrains.com/help/datagrip/data-sources-and-drivers-dialog.html) · [DataGrip 탐색기](https://www.jetbrains.com/help/datagrip/database-explorer.html) · [DBeaver 탐색기](https://dbeaver.com/docs/dbeaver/Database-Navigator/) · [DBeaver 거래 모드](https://dbeaver.com/docs/dbeaver/Auto-and-Manual-Commit-Modes/) · [Postico 쿼리 실행](https://eggerapps.at/postico2/documentation/sql-query-view.html)

편집·분석·비교 행에서는 문서에 표시된 기능 단위를 사용했다. [DataGrip 그리드](https://www.jetbrains.com/help/datagrip/data-editor-and-viewer.html) · [실행 계획](https://www.jetbrains.com/help/datagrip/query-execution-plan.html) · [로컬 이력](https://www.jetbrains.com/help/datagrip/local-history.html) · [다이어그램](https://www.jetbrains.com/help/datagrip/creating-diagrams.html) · [스키마 비교](https://www.jetbrains.com/help/datagrip/schema-comparison-and-migration.html) · [MongoDB](https://www.jetbrains.com/help/datagrip/mongodb.html)

[DBeaver SQL 편집·도구 목록](https://dbeaver.com/docs/dbeaver/) · [Query Manager](https://dbeaver.com/docs/dbeaver/Query-Manager/) · [실행 계획](https://dbeaver.com/docs/dbeaver/Query-Execution-Plan/) · [스키마 비교](https://dbeaver.com/docs/dbeaver/Schema-compare/) · [데이터 비교](https://dbeaver.com/docs/dbeaver/Data-compare/) · [Postico 가져오기·내보내기](https://eggerapps.at/postico2/documentation/import-export.html)

## 다음 개발판에서 갱신한 우선순위

alpha.6 이후에는 수동 커밋 기본값과 안전한 셀 반영을 한 흐름으로 검수한다. SQL 멀티 커서와 Oracle SYS_REFCURSOR 결과는 별도 작업으로 병행할 수 있다. 아래 표의 행 편집 ‘이후’ 순위는 이번 사용자 요청으로 앞당겼다. 현재 문장 실행, 자동완성, 내보내기 및 DDL 미리보기는 각각 독립적인 후속 기능이다. [네 기능의 범위와 시험](WORKSHEET-EDITING-PLAN.ko.md)

## 기존 비교에서 제안한 개발 순서

| 순서 | 사용자 작업과 선정 이유 | 구현 전 합격 기준 |
|---|---|---|
| 이번 변경 | 같은 Oracle 또는 PostgreSQL 계열 연결마다 JAR 위치를 다시 입력하는 문제를 해결한다. 기존 서버마다 다른 버전을 사용할 수 있어야 한다. | 서로 다른 계정의 두 프로필로 같은 기본 드라이버를 선택해 접속한다. 새 위치에 복사해 경로를 한 번 수정하고, 기존 세션을 닫아 원본을 제거한 뒤 두 프로필에서 재접속한다. 실행 중인 세션·다른 버전·다른 DBMS를 각각 확인한다. |
| 다음 1 | SQL 파일을 열어 커서가 있는 문장만 실행한다. 매번 문장을 선택하는 부담과 다른 문장을 실행할 위험을 함께 줄인다. | PostgreSQL 달러 인용, 주석, 문자열, Oracle 대체 인용, 블록과 슬래시 종료를 포함한 말뭉치로 실제 전송 범위를 확인한다. 해석이 모호하면 범위 선택을 요청한다. 쓰기 쿼리 재전송은 0회여야 한다. |
| 다음 2 | 테이블·열 이름을 완성하고 정의로 이동한다. 워크시트를 사용할 때 가장 반복되는 메타데이터 검색을 줄인다. | 두 스키마의 동명 테이블과 따옴표 식별자가 정확히 구별된다. 카탈로그 조회가 2초 지연돼도 입력은 계속 받고 이전 탭의 추천을 표시하지 않는다. 키맵·포커스와 실제 한글 IME를 함께 시험한다. |
| 다음 3 | 조회 결과를 CSV로 저장한 뒤, 필요한 조건으로 서버 측 정렬·필터를 적용한다. 복사 가능한 화면 데이터와 전체 실행 결과의 범위를 명시한다. | 100만 행 CSV의 행 수·Unicode·인용·NULL·빈 문자열을 왕복한다. 취소를 시험하고 부분 파일과 완성 파일이 구분되는지 확인한다. 필터는 일부 페이지만 읽은 상태에서도 전체 대상에 적용해야 한다. |
| 이후 | 행 편집과 DDL 미리보기, PG/Oracle 실행 계획을 추가한다. DB 쓰기와 실제 실행이 발생하는 작업이어서 조회 UI보다 더 엄격한 경계가 필요하다. | 복합 PK와 동시 수정·삭제, 키 없는 결과, 권한 거부, 연결 종료 직전 commit을 실서버로 시험한다. 계획만 요청한 동작이 SQL을 실행하지 않고 실제 실행을 선택한 경우에만 실행되는지 확인한다. |
| 전문 기능 | Oracle 소스 탐색·PL/SQL, ERD·스키마 비교, 문서·그래프 전용 뷰와 관리자 도구를 사용 빈도와 DB별 지원 범위에 따라 선택한다. | Oracle 19c/26ai, PG 목표 버전, SQLite 및 해당 비관계형 DB별로 별개 시나리오를 작성한다. 지원하는 자료형·쿼리 언어·취소·거래의 실제 결과를 기록한다. |

**입력 반응성과 데이터 보존은 모든 순서에 적용한다.** 네이티브 입력 처리 시간, 화면 표시까지 걸리는 시간, 앱과 JDBC 프로세스의 메모리, SQL 복구 결과를 각각 기록한다. 기존 4~5시간 측정은 합성 입력과 단일 세션이다. 다음 자동완성·객체 탐색 시험에는 여러 열린 탭, 한글 조합, 느린 서버, 강제 종료 후 마지막 완료 체크포인트와의 원문 대조를 추가한다. 경쟁 제품의 메모리 또는 충돌 빈도를 같은 조건에서 직접 측정한 자료는 이번 비교에 포함하지 않았다. [장시간 측정 및 한계](STABILITY.md) · [기능별 검수 결과](04-acceptance-review.md)

**호환성은 JDBC 연결, 전용 SQL/언어, 타입, 메타데이터, 플랫폼별로 판단한다.** PostgreSQL 10~19의 지정 버전은 macOS 매트릭스, Windows는 네이티브 기준 시험이 있다. Oracle 19c·26ai 실서버 성적은 Linux JDBC 시험이고 Oracle 데스크톱 양 OS의 전 항목 인증과 범위가 다르다. SQLite, Neo4j 및 Cassandra의 실측 범위도 따로 표기한다. [라이브러리 호환성 표](https://github.com/goeo1066/jdbc-for-rust/blob/eb147d5/docs/COMPATIBILITY.md)

이번 비교로 변경한 우선순위와 앞으로의 합격 조건은 [목표·시험](01-goals-and-tests.md)과 [제품 설계](02-product-spec.md)에 연결했다. 각 기능의 출시 여부는 [검수표](04-acceptance-review.md)에서 확인할 수 있다.
