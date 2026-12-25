//! The recycle bin of Windows.

use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use rust_i18n::t;
use windows::Win32::Foundation::{E_ABORT, E_UNEXPECTED, ERROR_CANCELLED};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOFX_EARLYFAILURE,
    FOFX_RECYCLEONDELETE, FileOperation, IFileOperation, IFileOperationProgressSink,
    IFileOperationProgressSink_Impl, IShellItem, SHCreateItemFromParsingName,
    TSF_DELETE_RECYCLE_IF_POSSIBLE,
};
use windows_core::{HRESULT, HSTRING, PCWSTR, Ref, Result, implement};

/// Moves the folder to the recycle bin. Where there is none, it stays.
pub fn recycle(folder: &Path) -> io::Result<()> {
    let folder = HSTRING::from(std::path::absolute(folder)?.as_os_str());
    // The shell needs a thread with a COM of its own kind.
    let thread = std::thread::spawn(move || {
        // SAFETY: each success is paired with `CoUninitialize`, after the last COM object is gone.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
        let result = move_to_bin(&folder);
        // SAFETY: as above.
        unsafe { CoUninitialize() };
        result
    });
    let result = thread.join();
    result.unwrap_or_else(|_| Err(windows_core::Error::from(E_UNEXPECTED).into()))
}

fn move_to_bin(folder: &HSTRING) -> io::Result<()> {
    let has_no_bin = Arc::new(AtomicBool::new(false));
    let only_to_bin = IFileOperationProgressSink::from(OnlyToBin(has_no_bin.clone()));
    // SAFETY: COM is ready on this thread, and all objects end here.
    let result = unsafe { delete(folder, &only_to_bin) };
    if has_no_bin.load(Relaxed) {
        return Err(io::Error::other(t!("themes.no-bin")));
    }
    Ok(result?)
}

/// # Safety
/// COM must be ready on this thread.
unsafe fn delete(folder: &HSTRING, sink: &IFileOperationProgressSink) -> Result<()> {
    // SAFETY: the caller took care of COM, and the name is valid.
    unsafe {
        let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        operation.SetOperationFlags(
            FOF_ALLOWUNDO
                | FOF_NOCONFIRMATION
                | FOF_NOERRORUI
                | FOF_SILENT
                | FOFX_EARLYFAILURE
                | FOFX_RECYCLEONDELETE,
        )?;
        let item: IShellItem = SHCreateItemFromParsingName(folder, None)?;
        operation.DeleteItem(&item, sink)?;
        operation.PerformOperations()?;
        match operation.GetAnyOperationsAborted()?.as_bool() {
            true => Err(ERROR_CANCELLED.into()),
            false => Ok(()),
        }
    }
}

/// Stops what would be deleted for good, as on a drive without a recycle bin.
#[implement(IFileOperationProgressSink)]
struct OnlyToBin(Arc<AtomicBool>);

impl IFileOperationProgressSink_Impl for OnlyToBin_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Result<()> {
        // Windows takes the flag away if it cannot recycle the item.
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            self.0.store(true, Relaxed);
            return Err(E_ABORT.into());
        }
        Ok(())
    }

    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }

    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }

    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }

    fn PreMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> Result<()> {
        Ok(())
    }

    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }

    fn PreCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> Result<()> {
        Ok(())
    }

    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }

    fn PostDeleteItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }

    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }

    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }

    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }

    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }

    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_deleted_for_good() {
        let has_no_bin = Arc::new(AtomicBool::new(false));
        let sink = IFileOperationProgressSink::from(OnlyToBin(has_no_bin.clone()));
        // SAFETY: the sink does not look at the item.
        let ask = |flags| unsafe { sink.PreDeleteItem(flags, None) };
        assert!(ask(TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 | 1).is_ok());
        assert!(!has_no_bin.load(Relaxed));
        assert!(ask(1).is_err());
        assert!(has_no_bin.load(Relaxed));
    }
}
