# PieCrust

베이스 하네스 위에 Rust UI와 샌드박스를 얹어 만드는 코딩 어시스턴트.

## Language

**하네스**:
모델 호출, 에이전트 루프, 도구 실행, 세션을 담당하는 기반 프로그램. PieCrust는 직접 만들지 않고 기존 것(pi, opencode 등)을 쓴다.
_Avoid_: 에이전트, 백엔드, 엔진

**하네스 레이어**:
하네스를 고치지 않고 그 위에 얹는 PieCrust 고유의 동작 묶음. 하네스의 확장 지점을 통해 로드된다.
_Avoid_: 플러그인 묶음, 커스텀 하네스

**UI**:
세션 프로세스에 붙는 Rust 프론트엔드. TUI와 GUI가 있고, 렌더링과 입력만 맡으며 하네스 로직을 담지 않는다.
_Avoid_: 클라이언트, 프론트

**세션 프로세스**:
샌드박스 밖에서 세션마다 하나씩 도는 신뢰하는 프로세스. 경계 관리자, 프록시, 세션 상태를 가지며 UI는 여기에 붙었다 떨어진다.
_Avoid_: 데몬, 서버, 백엔드

**샌드박스**:
하네스와 하네스가 실행하는 모든 것이 호스트와 분리되어 도는 격리 환경. 세션마다 하나이고, 터미널을 열면 하나가 더 있다. 안쪽은 모두 신뢰하지 않는다.
_Avoid_: 컨테이너(수단 중 하나일 뿐이다)

**경계 관리자**:
세션 프로세스 안에서 샌드박스를 띄우고 샌드박스 정책을 강제하며 승인을 판정하는 부분. 승인된 호스트 명령도 대신 실행한다.
_Avoid_: 브로커, 데몬, 승인 hook

**승인**:
샌드박스의 경계를 넘는 요청을 사용자가 UI에서 허용할지 정하는 절차. 샌드박스 안 실행에는 받지 않는다.
_Avoid_: 권한 요청, 컨펌

**제공사**:
모델을 만들어 API로 파는 회사. 사용자가 세션에서 모델을 고르면 그 제공사로 대화가 가고, 그 제공사의 키만 쓰인다.
_Avoid_: 프로바이더, 벤더

**워크스페이스**:
에이전트가 작업하는 프로젝트 디렉터리. 샌드박스 안에서 자유롭게 쓸 수 있는 유일한 호스트 위치이며 내용은 신뢰하지 않는다.
_Avoid_: 프로젝트 폴더, 작업 디렉터리, cwd

**전용 폴더**:
사용자가 새 세션을 시작할 때 고르면 PieCrust가 만들어 주는, 그 저장소의 다른 작업 자리. 제 branch를 가지며 그 세션의 워크스페이스가 된다. 원래 폴더의 파일과 branch는 그대로다. 갈라낸 세션도 같은 전용 폴더를 쓴다.
_Avoid_: 워크트리, 사본, 세션 폴더

**샌드박스 정책**:
샌드박스가 허용하는 파일 경로, 네트워크 도메인, git 저장소, loopback port를 정한 규칙. 세션을 시작할 때 읽는다. 워크스페이스 밖 사용자 설정에만 둔다.
_Avoid_: 권한 설정, 퍼미션

**작업**:
에이전트가 샌드박스 안에서 배경으로 돌려 두는 명령. 실행이 끝나도 계속 돌며, 실행을 중단하면 그 실행이 시작한 작업이, 세션이 끝나면 모든 작업이 끝난다. 상태는 안에서 온 말이다. 작업 패널은 승인된 호스트 명령도 따로 보여 준다.
_Avoid_: 데몬, 서버, 태스크

**터미널**:
사용자가 세션 안에서 쓰는 셸. 에이전트와 같은 규칙의 둘째 샌드박스에서 돌고 세션마다 하나다. 에이전트의 실행을 중단해도 남고 세션이 끝나면 끝난다. 화면에 보이는 것은 안에서 온 말이다. TUI를 뜻할 때는 터미널 화면이라고 적는다.
_Avoid_: 콘솔, PTY

**훅**:
정해진 때(세션 시작, 메시지, 도구 앞과 뒤, 끝)에 샌드박스 안에서 도는 사용자의 명령. 막거나 글을 더할 수만 있다. 안의 코드가 건너뛸 수 있으므로 편의이고 안전장치가 아니다. 저장소의 것은 돌지 않는다.
_Avoid_: 승인 hook, 검사기, 트리거

**플러그인**:
사용자가 폴더에서 복사해 설치하고, 이름과 온 곳과 모든 명령을 보고 켠 스킬, 명령, 훅, MCP 서버의 묶음. 켠 것은 그 내용의 해시에 묶인다.
_Avoid_: 확장(pi의 것), 하네스 레이어, 마켓플레이스

**갈라내기**:
앞에 보낸 메시지를 골라, 그 앞까지의 대화로 새 세션을 여는 것. 지금 세션은 그대로 남고, 고른 메시지는 새 세션의 입력창에 놓인다. 화면에서는 "이전 대화에서 새 세션"이라고 부르고, 메시지의 단추는 "여기서 새 세션"이다. 명령은 `/갈라내기`와 `/fork`다.
_Avoid_: 포크, 분기, 브랜치

**되돌리기**:
갈라내면서 워크스페이스의 파일도 그 메시지를 보내기 전으로 돌리는 것. 무엇이 바뀌는지 먼저 보이고, 고른 파일만 바꾼다. 30일 안에는 되돌리기를 취소할 수 있다. commit과 이미 밖으로 나간 것은 되돌리지 않는다.
_Avoid_: 롤백, 체크포인트, 리셋

**탐색자**:
에이전트가 찾아보는 일을 맡기는, 같은 샌드박스 안의 다른 모델. 읽기만 하도록 꾸몄을 뿐이고 권한은 에이전트와 같다. 대화를 모르고, 사용자에게 묻지 못하며, 다른 탐색자를 띄우지 못한다. 상태, 모델, 답은 안에서 온 말이다. 작업 패널에 따로 보인다.
_Avoid_: 서브에이전트, 읽기 전용 에이전트

**Own agent** (`내 에이전트`):
A role that the user writes down as a file in their own folder: name, description, model, tools and instructions. The agent calls it and gives it a task, as it does with an explorer. It runs in the same sandbox with the same rights as the agent. A file of the same shape in a repository is not an own agent.
_Avoid_: 서브에이전트, 커스텀 에이전트, 팀원

**Advice** (`조언`):
One hard question that the agent asks once of a stronger model of the maker chosen now. The adviser sees only the text and files that the agent picked for it, and has no tools.
_Avoid_: 오라클, 어드바이저, 자문

**Part** (`파트`):
One of two to four sessions that the user starts from a proposal of the agent, each in an own folder and with a share of the cost limit. Its first message is the text that the user has read. Its result is a branch. PieCrust does not say whether the work succeeded.
_Avoid_: 팀원, 워커, 서브에이전트

**Lead**:
The session whose agent proposed the parts and in which the user started them. It only has a list of them: it does not steer them, and nothing that they do reaches its agent. On the screen it is "이 세션".
_Avoid_: 리더, 오케스트레이터, 부모
