use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{CloseHandle, ERROR_MORE_DATA};
use windows::Win32::System::RestartManager::{
    CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources,
    RmStartSession,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
use windows::core::PCWSTR;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockingProcess {
    pub pid: u32,
    pub name: String,
    pub service_short_name: String,
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn collect_target_files(path: &Path, limit: usize) -> Vec<PathBuf> {
    if path.is_file() {
        return vec![path.to_path_buf()];
    }
    let mut files = Vec::new();
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if files.len() >= limit {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if files.len() >= limit {
                break;
            }
            let p = entry.path();
            if p.is_file() {
                files.push(p);
            } else if p.is_dir() {
                stack.push(p);
            }
        }
    }
    files
}

/// Uses the Windows Restart Manager API to discover all processes holding locks on `path`.
pub fn find_locking_processes(path: &Path) -> Result<Vec<LockingProcess>, String> {
    let files = collect_target_files(path, 256);
    if files.is_empty() {
        return Ok(Vec::new());
    }

    let wide_paths: Vec<Vec<u16>> = files
        .iter()
        .map(|p| to_wide_null(&p.to_string_lossy()))
        .collect();
    let ptrs: Vec<PCWSTR> = wide_paths.iter().map(|w| PCWSTR(w.as_ptr())).collect();

    unsafe {
        let mut session: u32 = 0;
        let mut session_key = [0u16; (CCH_RM_SESSION_KEY as usize) + 1];
        let start_err = RmStartSession(
            &mut session,
            0,
            windows::core::PWSTR(session_key.as_mut_ptr()),
        );
        if start_err.0 != 0 {
            return Err(format!("RmStartSession failed with code {}", start_err.0));
        }

        let reg_err = RmRegisterResources(session, Some(&ptrs), None, None);
        if reg_err.0 != 0 {
            let _ = RmEndSession(session);
            return Err(format!(
                "RmRegisterResources failed with code {}",
                reg_err.0
            ));
        }

        let mut needed: u32 = 0;
        let mut count: u32 = 0;
        let mut reboot_reasons: u32 = 0;
        let first_err = RmGetList(session, &mut needed, &mut count, None, &mut reboot_reasons);

        let mut dedup: BTreeMap<u32, LockingProcess> = BTreeMap::new();
        if first_err == ERROR_MORE_DATA && needed > 0 {
            let mut infos = vec![RM_PROCESS_INFO::default(); needed as usize];
            count = needed;
            let second_err = RmGetList(
                session,
                &mut needed,
                &mut count,
                Some(infos.as_mut_ptr()),
                &mut reboot_reasons,
            );
            if second_err.0 == 0 {
                for info in infos.into_iter().take(count as usize) {
                    let pid = info.Process.dwProcessId;
                    let name_end = info
                        .strAppName
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(info.strAppName.len());
                    let name = String::from_utf16_lossy(&info.strAppName[..name_end]);

                    let svc_end = info
                        .strServiceShortName
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(info.strServiceShortName.len());
                    let service_short_name =
                        String::from_utf16_lossy(&info.strServiceShortName[..svc_end]);

                    dedup.entry(pid).or_insert(LockingProcess {
                        pid,
                        name: if name.is_empty() {
                            format!("PID {pid}")
                        } else {
                            name
                        },
                        service_short_name,
                    });
                }
            }
        }

        let _ = RmEndSession(session);
        Ok(dedup.into_values().collect())
    }
}

/// Terminates a locking process by PID.
pub fn kill_process(pid: u32) -> Result<(), String> {
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE, false, pid)
            .map_err(|e| format!("OpenProcess({pid}) failed (may require Admin): {e}"))?;
        let res = TerminateProcess(handle, 1)
            .map_err(|e| format!("TerminateProcess({pid}) failed: {e}"));
        let _ = CloseHandle(handle);
        res
    }
}
