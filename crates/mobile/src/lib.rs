//! Borderust for phones. The app talks to it in JSON, with one call for each
//! direction.

use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use jni::{
    Env, EnvUnowned,
    errors::{Error, ThrowRuntimeExAndDefault},
    objects::{JObject, JString},
};

use phone::{Command, Phone};

pub mod phone;
pub mod typing;

/// One is enough for the whole app.
static PHONE: Mutex<Option<Arc<Phone>>> = Mutex::new(None);

/// So that the app notices when it was stopped meanwhile.
const LONGEST_WAIT: Duration = Duration::from_secs(1);

fn phone() -> Option<Arc<Phone>> {
    let phone = PHONE.lock().unwrap_or_else(PoisonError::into_inner);
    phone.clone()
}

/// Ends the running phone and starts another one, if there is a `setup`.
/// Returns what went wrong.
fn replace(setup: Option<&str>) -> Option<String> {
    let mut phone = PHONE.lock().unwrap_or_else(PoisonError::into_inner);
    // Somebody may still be waiting for news from it.
    if let Some(old) = phone.take() {
        old.send(Command::Stop);
    }
    let setup = serde_json::from_str(setup?).map_err(Into::into);
    match setup.and_then(Phone::start) {
        Ok(new) => {
            *phone = Some(Arc::new(new));
            None
        }
        Err(error) => Some(format!("{error:#}")),
    }
}

fn text<'a>(env: &mut Env<'a>, text: Option<String>) -> Result<JString<'a>, Error> {
    text.map_or_else(|| Ok(JString::null()), |text| env.new_string(text))
}

/// `start(setup: String): String?`, which says why it did not work.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_niklas970_borderust_Native_start<'a>(
    mut env: EnvUnowned<'a>,
    _: JObject<'a>,
    setup: JString<'a>,
) -> JString<'a> {
    let start = |env: &mut Env<'a>| {
        let setup = setup.try_to_string(env)?;
        text(env, replace(Some(&setup)))
    };
    env.with_env(start).resolve::<ThrowRuntimeExAndDefault>()
}

/// `stop()`
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_niklas970_borderust_Native_stop<'a>(
    _: EnvUnowned<'a>,
    _: JObject<'a>,
) {
    replace(None);
}

/// `send(command: String)`
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_niklas970_borderust_Native_send<'a>(
    mut env: EnvUnowned<'a>,
    _: JObject<'a>,
    command: JString<'a>,
) {
    let send = |env: &mut Env<'a>| {
        let command = serde_json::from_str(&command.try_to_string(env)?);
        if let (Some(phone), Ok(command)) = (phone(), command) {
            phone.send(command);
        }
        Ok::<_, Error>(())
    };
    env.with_env(send).resolve::<ThrowRuntimeExAndDefault>();
}

/// `next(): String?` waits a moment for news.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_niklas970_borderust_Native_next<'a>(
    mut env: EnvUnowned<'a>,
    _: JObject<'a>,
) -> JString<'a> {
    let next = |env: &mut Env<'a>| {
        let news = phone().and_then(|phone| phone.next(LONGEST_WAIT));
        text(env, news.and_then(|news| serde_json::to_string(&news).ok()))
    };
    env.with_env(next).resolve::<ThrowRuntimeExAndDefault>()
}
