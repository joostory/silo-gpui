# silo-gpui

**Rust + GPUI**로 만든 고속 macOS 파일 탐색기 `silo`입니다.

- 공통 기능 명세: [SPEC.md](./SPEC.md)
- 비교 구현체: `../silo-swift` (Swift + AppKit)

## 기술 스택

- **언어/UI:** Rust, `gpui 0.2.2` (`runtime_shaders`, `uniform_list`, 커스텀 `EntityInputHandler`)
- **파일시스템/유틸:** `notify` (macOS FSEvents 변경 감지), `trash` (휴지통 이동), `open` (기본 앱 실행), `objc2` (`NSWorkspace` 실제 `.app` 아이콘 추출)
- **빌드:** Cargo (`Cargo.toml`), macOS `.app` 번들 스크립트 (`scripts/bundle-app.sh`)

## 빌드

```bash
# 개발 빌드 및 실행
cargo run -- .

# 단위 테스트
cargo test

# 릴리즈 바이너리 빌드 (target/release/silo-gpui)
cargo build --release

# macOS 앱 번들만 생성 (dist/Silo.app)
./scripts/bundle-app.sh
```

> `scripts/bundle-app.sh`를 인자 없이 실행하면 `dist/Silo.app` 번들만 생성합니다.

## 설치

### 방법 1: 한 번에 설치 (권장)

릴리즈 빌드 → `dist/Silo.app` 생성 → `~/Applications/Silo.app` 및 `~/.local/bin/silo-gpui` 복사를 한 번에 실행합니다.

```bash
./scripts/bundle-app.sh --install

# 기본 `silo` 명령어로 연결하려면:
ln -sf ~/.local/bin/silo-gpui ~/.local/bin/silo
```

- **Spotlight 실행:** `⌘Space` → `Silo` 입력
- **터미널 실행:** `silo .` 또는 `silo ~/Downloads`

### 방법 2: 수동 설치

```bash
./scripts/bundle-app.sh

# Spotlight용 macOS 앱 설치 (개인용: ~/Applications, 공용: /Applications)
mkdir -p ~/Applications
rm -rf ~/Applications/Silo.app
cp -R ./dist/Silo.app ~/Applications/

# 터미널 CLI 설치
mkdir -p ~/.local/bin
cp ./target/release/silo-gpui ~/.local/bin/silo-gpui
ln -sf ~/.local/bin/silo-gpui ~/.local/bin/silo
```

## 제거

```bash
# macOS 앱 제거
rm -rf ~/Applications/Silo.app
# (/Applications 에 설치했다면) rm -rf /Applications/Silo.app

# CLI 바이너리 및 심볼릭 링크 제거
rm -f ~/.local/bin/silo-gpui
# silo 링크가 silo-gpui를 가리키고 있다면 함께 제거
rm -f ~/.local/bin/silo

# (선택) 앱 아이콘 임시 캐시 제거
rm -rf /tmp/silo-gpui-icons
```

## 주요 단축키

| 단축키 | 동작 |
| --- | --- |
| `Tab` | 좌측 폴더 트리 ↔ 우측 파일 리스트 포커스 전환 |
| `↑` / `↓` | 항목 이동 (`Shift + ↑/↓`: 범위 다중 선택) |
| `←` / `→` | 트리에서 폴더 접기 / 펼치기 |
| `Cmd + 클릭` / `Shift + 클릭` / `Cmd + A` | 다중 선택 / 범위 선택 / 전체 선택 |
| `Enter` / `Cmd + O` / 더블클릭 | 폴더 진입 또는 기본 앱으로 열기 |
| `Space` | Quick Look 미리보기 토글 |
| `Cmd + I` | 파일 정보 보기 |
| `Cmd + ↑` | 상위 폴더로 이동 |
| `Cmd + [` / `Cmd + ]` | 방문 기록 뒤로 / 앞으로 |
| `Cmd + Shift + .` | 숨김 파일 표시 토글 |
| `Cmd + Shift + N` | 새 폴더 만들기 |
| `F2` | 이름 변경 |
| `Cmd + C` / `Cmd + X` / `Cmd + V` | 복사 / 잘라내기 / 붙여넣기 |
| `Cmd + Backspace` | 휴지통으로 이동 |
| `Cmd + Option + C` | 선택한 항목 전체 경로 복사 |
| `Cmd + L` / `Cmd + F` | 경로 직접 입력 / 현재 폴더 빠른 필터 |
| `Cmd + W` / `Cmd + Q` | 창 닫기 (마지막 창 닫힘 시 앱 종료) / 앱 종료 |
| 우클릭 / 드래그 앤 드롭 | 컨텍스트 메뉴 / 다중 파일 폴더 이동 |
