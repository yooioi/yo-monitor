// 在 Windows 上 release 构建时不弹出控制台窗口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    desktop_monitor_lib::run()
}
