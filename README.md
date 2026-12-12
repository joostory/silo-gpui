# silo-gpui

**Rust + GPUI**로 만드는 고속 파일 탐색기 `silo`입니다.

- 공통 기능 명세: [SPEC.md](./SPEC.md)
- 비교 구현체: `../silo-swift` (Swift + AppKit)

## 기술 스택 방향

- **언어/UI:** Rust, `gpui`, `gpui-component` (`Tree`, `DataTable`, `VirtualList`, 리사이즈 패널)
- **파일시스템/유틸:** `notify`(변경 감지), `trash`(휴지통 이동), `open`(기본 앱 실행), `jwalk` / `nucleo`(향후 검색)
- **빌드:** Cargo (`Cargo.toml`)

## CLI 연결 예정

릴리즈 빌드 후 바이너리를 `~/.local/bin/silo-gpui`에 두고, 기본 `silo` 명령으로 심볼릭 링크를 겁니다.

```bash
ln -sf ~/.local/bin/silo-gpui ~/.local/bin/silo
silo .
```
