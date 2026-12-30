//! `import js`: JavaScript in a QuickJS sandbox. The code reaches nothing
//! outside it (no files, no network, no processes); what it produces comes
//! back as text. Memory, stack and the time of each call are limited.

#[allow(unused_imports)]
use crate::prelude::*;
use crate::value::Value;
use crate::vm::Vm;

#[cfg(feature = "js")]
pub(crate) use sandbox::Sandbox;

#[cfg(feature = "js")]
mod sandbox {
    use rquickjs::{CatchResultExt, Coerced, Context, Runtime};
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    /// How long one `js.eval`, with the promises it settles, may run.
    const TIME: Duration = Duration::from_secs(2);

    pub(crate) struct Sandbox {
        // Declared first: the context must be dropped before its runtime.
        context: Context,
        runtime: Runtime,
        deadline: Rc<Cell<Instant>>,
    }

    impl Sandbox {
        pub(crate) fn new() -> Result<Sandbox, String> {
            let failed = |e: rquickjs::Error| format!("cannot start JavaScript: {e}");
            let runtime = Runtime::new().map_err(failed)?;
            runtime.set_memory_limit(256 * 1024 * 1024);
            runtime.set_max_stack_size(512 * 1024);
            let deadline = Rc::new(Cell::new(Instant::now()));
            let until = Rc::clone(&deadline);
            runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() > until.get())));
            let context = Context::full(&runtime).map_err(failed)?;
            Ok(Sandbox { context, runtime, deadline })
        }

        pub(crate) fn eval(&self, source: &str) -> Result<String, String> {
            self.deadline.set(Instant::now() + TIME);
            let result = self.context.with(|ctx| {
                let value = ctx.eval::<rquickjs::Value<'_>, _>(source).catch(&ctx).map_err(|e| e.to_string())?;
                if value.is_undefined() || value.is_null() {
                    return Ok(String::new());
                }
                value.get::<Coerced<String>>().map(|s| s.0).map_err(|e| e.to_string())
            });
            // Promise reactions, within the same time.
            while matches!(self.runtime.execute_pending_job(), Ok(true)) && Instant::now() <= self.deadline.get() {}
            result
        }
    }
}

pub(super) fn call(vm: &mut Vm, name: &str, args: &[Value]) -> Result<Value, String> {
    #[cfg(feature = "js")]
    match name {
        "js.eval" => {
            let source = super::text(&args[0], name)?;
            if vm.js.is_none() {
                match Sandbox::new() {
                    Ok(sandbox) => vm.js = Some(sandbox),
                    Err(e) => return Ok(vm.err(e)),
                }
            }
            let result = vm.js.as_ref().map(|sandbox| sandbox.eval(source)).unwrap_or_else(|| Ok(String::new()));
            Ok(match result {
                Ok(text) => vm.ok(Value::str(&text)),
                Err(e) => vm.err(e),
            })
        }
        "js.reset" => {
            vm.js = None;
            Ok(Value::Nil)
        }
        _ => Err(format!("builtin `{name}` is not implemented by this runtime")),
    }
    #[cfg(not(feature = "js"))]
    {
        match name {
            "js.eval" => {
                let source = super::text(&args[0], name)?;
                Ok(match vm.host.js_eval(source) {
                    Some(Ok(text)) => vm.ok(Value::str(&text)),
                    Some(Err(e)) => vm.err(e),
                    None => vm.err("JavaScript is not part of this runtime"),
                })
            }
            "js.reset" => {
                vm.host.js_reset();
                Ok(Value::Nil)
            }
            _ => Err(format!("builtin `{name}` is not implemented by this runtime")),
        }
    }
}
