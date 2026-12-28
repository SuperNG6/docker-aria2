//! 仅在这里封装 Linux 进程信号、时间和 POSIX ERE 的 C 接口。
#![allow(unsafe_code)]
use std::{
    ffi::{CString, OsStr},
    io,
    mem::MaybeUninit,
    os::unix::ffi::OsStrExt,
};

/// aria2c 可能忽略 SIGCHLD。恢复默认值，确保等待 mv、curl 能取得真实状态。
pub fn reset_children() -> io::Result<()> {
    // SAFETY: 在单线程入口执行，SIG_DFL 是标准信号处理常量。
    if unsafe { libc::signal(libc::SIGCHLD, libc::SIG_DFL) } == libc::SIG_ERR {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn timestamp(compact: bool) -> String {
    let mut tm = MaybeUninit::uninit();
    // SAFETY: localtime_r 成功后才能读取其写入的 tm。
    let tm = unsafe {
        let now = libc::time(std::ptr::null_mut());
        if libc::localtime_r(&now, tm.as_mut_ptr()).is_null() {
            return now.to_string();
        }
        tm.assume_init()
    };
    let (y, m, d, h, i, s) = (
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec,
    );
    if compact {
        format!("{y:04}{m:02}{d:02}-{h:02}{i:02}{s:02}")
    } else {
        format!("{y:04}/{m:02}/{d:02} {h:02}:{i:02}:{s:02}")
    }
}

pub struct Ere(Box<libc::regex_t>);
impl Ere {
    pub fn compile(pattern: &str) -> io::Result<Self> {
        let mut out = Box::<libc::regex_t>::new_uninit();
        let text = CString::new(pattern)?;
        // SAFETY: C 字符串覆盖整个调用，编译结果固定在堆上，仅成功时接管并析构。
        unsafe {
            if libc::regcomp(
                out.as_mut_ptr(),
                text.as_ptr(),
                libc::REG_EXTENDED | libc::REG_ICASE,
            ) != 0
            {
                return Err(io::Error::other("过滤正则表达式无效"));
            }
            Ok(Self(out.assume_init()))
        }
    }
    /// 和 find -iregex 一样要求整个字节串匹配，不改写捕获组编号。
    pub fn matches(&self, value: &OsStr) -> io::Result<bool> {
        let text = CString::new(value.as_bytes())?;
        let mut span = MaybeUninit::<libc::regmatch_t>::uninit();
        // SAFETY: regexec 只写一个匹配范围，未匹配或执行失败时不读该范围。
        unsafe {
            match libc::regexec(&*self.0, text.as_ptr(), 1, span.as_mut_ptr(), 0) {
                0 => {
                    let m = span.assume_init();
                    Ok(m.rm_so == 0 && m.rm_eo as usize == text.as_bytes().len())
                }
                libc::REG_NOMATCH => Ok(false),
                _ => Err(io::Error::other("执行过滤正则失败")),
            }
        }
    }
}
impl Drop for Ere {
    fn drop(&mut self) {
        // SAFETY: 仅对成功编译的对象调用一次 regfree。
        unsafe { libc::regfree(&mut *self.0) }
    }
}
