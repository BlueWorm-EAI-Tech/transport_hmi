# 搬运机器人 TCP 控制端

基于 Rust + egui/eframe 的 Linux/Windows 原生 HMI, 作为 TCP 服务端接受机器人连接, 协议见 [通信协议](docs/wifi_communication_protocol.md).

## 构建与运行

Linux:

```bash
export CARGO_TARGET_DIR="$HOME/.cache/transport_hmi/target"
cargo build --release --locked
"$CARGO_TARGET_DIR/release/transport_hmi"
```

Windows (PowerShell):

```powershell
cargo build --release --locked
.\target\release\transport_hmi.exe
```
