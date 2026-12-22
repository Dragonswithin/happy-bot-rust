//! The part of COM that the Windows adapters share.
//!
//! `Apartment` prepares the current thread, `text` takes over a string that
//! Windows allocated, and `Object` calls a component by the names of its
//! members, the way a script does. Everything here blocks, so callers run on
//! a thread that may wait.
use std::marker::PhantomData;
use windows::{
    Win32::System::{
        Com::{
            CLSCTX_INPROC_SERVER, CLSIDFromProgID, COINIT_APARTMENTTHREADED,
            COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
            CoUninitialize, DISPATCH_FLAGS, DISPATCH_METHOD, DISPATCH_PROPERTYGET,
            DISPATCH_PROPERTYPUT, DISPPARAMS, IDispatch,
        },
        Ole::DISPID_PROPERTYPUT,
        Variant::VARIANT,
    },
    core::{BSTR, GUID, HSTRING, PCWSTR, PWSTR, Result},
};

/// COM on this thread for as long as the value lives. The shell and the search
/// components expect a single-threaded apartment.
pub(crate) struct Apartment(bool, PhantomData<*const ()>);
impl Apartment {
    pub fn enter() -> Self {
        // SAFETY: a successful call is matched by one in `drop`, on this thread.
        let entered =
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        Self(entered.is_ok(), PhantomData)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: matches the successful call in `enter`.
            unsafe { CoUninitialize() };
        }
    }
}

/// Copy a string that Windows allocated for the caller, and free it.
pub(crate) fn text(value: PWSTR) -> Option<String> {
    if value.is_null() {
        return None;
    }
    // SAFETY: the callers pass a zero-ended string that they own, once.
    unsafe {
        let text = value.to_string().ok();
        CoTaskMemFree(Some(value.0.cast()));
        text
    }
}

/// A component that is called by the names of its members.
pub(crate) struct Object(IDispatch);
impl Object {
    /// A new component, by the name it is registered under.
    pub fn create(name: &str) -> Result<Self> {
        // SAFETY: the name outlives the call, and the interface is checked.
        unsafe {
            let class = CLSIDFromProgID(&HSTRING::from(name))?;
            Ok(Self(CoCreateInstance(&class, None, CLSCTX_INPROC_SERVER)?))
        }
    }
    pub fn call(&self, name: &str, arguments: Vec<VARIANT>) -> Result<VARIANT> {
        self.invoke(name, DISPATCH_METHOD, arguments)
    }
    /// Call a member that answers with another component.
    pub fn open(&self, name: &str, arguments: Vec<VARIANT>) -> Result<Self> {
        IDispatch::try_from(&self.call(name, arguments)?).map(Self)
    }
    pub fn get(&self, name: &str) -> Result<VARIANT> {
        self.invoke(name, DISPATCH_PROPERTYGET, Vec::new())
    }
    pub fn set(&self, name: &str, value: VARIANT) -> Result<()> {
        self.invoke(name, DISPATCH_PROPERTYPUT, vec![value])
            .map(drop)
    }
    fn invoke(
        &self,
        name: &str,
        flags: DISPATCH_FLAGS,
        mut arguments: Vec<VARIANT>,
    ) -> Result<VARIANT> {
        const USER_LANGUAGE: u32 = 0x400;
        let name = HSTRING::from(name);
        // Windows wants the last argument first.
        arguments.reverse();
        let mut assigned = DISPID_PROPERTYPUT;
        let mut parameters = DISPPARAMS {
            rgvarg: arguments.as_mut_ptr(),
            cArgs: arguments.len() as u32,
            ..Default::default()
        };
        if flags == DISPATCH_PROPERTYPUT {
            parameters.rgdispidNamedArgs = &mut assigned;
            parameters.cNamedArgs = 1;
        }
        let mut member = 0;
        let mut answer = VARIANT::default();
        // SAFETY: the name, the arguments and the results live here until both
        // calls have returned, and the counts match them.
        unsafe {
            let none = GUID::zeroed();
            self.0
                .GetIDsOfNames(&none, &PCWSTR(name.as_ptr()), 1, USER_LANGUAGE, &mut member)?;
            self.0.Invoke(
                member,
                &none,
                USER_LANGUAGE,
                flags,
                &parameters,
                Some(&mut answer),
                None,
                None,
            )?;
        }
        Ok(answer)
    }
}

/// The text in an answer of `Object`.
pub(crate) fn string(value: &VARIANT) -> Result<String> {
    BSTR::try_from(value).map(|text| String::from_utf16_lossy(&text))
}
