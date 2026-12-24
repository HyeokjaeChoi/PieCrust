# LLM 키와 git token은 OS 자격 증명 저장소에서 세션 프로세스만 읽는다

LLM 키와 git token을 macOS Keychain, Windows Credential Manager, Linux Secret Service에 두고 세션 프로세스가 시작할 때 읽는다. 샌드박스에서는 이 저장소들에 닿을 수 없고, macOS에서는 실제로 막히는 것을 확인했다([기록](../evidence/m0-s3-pi-macos-sandbox.md)). 하네스에는 세션마다 새로 만든 token만 주고, 진짜 자격 증명은 프록시가 밖으로 보내는 요청에만 붙인다.

## Considered Options

- **환경 변수**: 같은 사용자의 다른 프로세스가 읽을 수 있다. macOS에서는 샌드박스 규칙 두 개가 함께 있어야만 막혔다.
- **설정 파일**: 평문으로 남고 백업과 동기화에 딸려 간다.
- **`gh auth token`**: 편하지만 보통 모든 저장소와 workflow를 바꿀 수 있는 넓은 권한이다. 기본으로 쓰지 않는다.

## Consequences

- 사용자는 저장소를 좁히고 Workflows 권한을 뺀 fine-grained token을 따로 만들어야 한다. 그런 push를 GitHub가 거부하는지는 문서로만 확인했다.
- Secret Service가 없는 Linux에서는 키를 저장할 수 없다. 그때의 대안은 M4에서 정한다.
- MCP 서버의 token도 같은 곳에 있다. 서버의 이름이 아니라 주소에 묶는다([ADR 0011](0011-mcp-servers.md)).
- 로그인(OAuth)으로 받은 token은 세션 프로세스가 쓰기도 한다([ADR 0014](0014-mcp-sign-in.md)).
