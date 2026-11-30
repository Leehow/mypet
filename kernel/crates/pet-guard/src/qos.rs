/// macOS Apple Silicon Efficiency-Core (E-Core) scheduling via QoS class.
/// Used to pin Crucible surgery builds and background REM tasks to E-Cores.
#[cfg(target_os = "macos")]
pub fn demote_current_thread_to_ecores() -> bool {
    const QOS_CLASS_BACKGROUND: u32 = 0x09;
    unsafe extern "C" {
        fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: libc::c_int) -> libc::c_int;
    }
    unsafe { pthread_set_qos_class_self_np(QOS_CLASS_BACKGROUND, 0) == 0 }
}

#[cfg(not(target_os = "macos"))]
pub fn demote_current_thread_to_ecores() -> bool {
    false
}
