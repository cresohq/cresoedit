//! The functions that `NativeSmart.kt` declares.

use std::time::Duration;

use jni::errors::ErrorPolicy;
use jni::objects::{JByteArray, JObject, JString};
use jni::strings::JNIString;
use jni::sys::{jboolean, jint, jlong};
use jni::{Env, EnvUnowned, jni_str};

use crate::computers::{self, Error, Read};

/// Every error becomes an `IOException`, which is what the HTTP client of the app expects of a connection.
struct Throws;

impl<T: Default> ErrorPolicy<T, Error> for Throws {
    type Captures<'local: 'method, 'method> = ();

    fn on_error<'local: 'method, 'method>(
        env: &mut Env<'local>,
        (): &mut Self::Captures<'local, 'method>,
        error: Error,
    ) -> jni::errors::Result<T> {
        if !env.exception_check() {
            throw(env, &error)?;
        }
        Ok(T::default())
    }

    fn on_panic<'local: 'method, 'method>(
        env: &mut Env<'local>,
        (): &mut Self::Captures<'local, 'method>,
        _panic: Box<dyn std::any::Any + Send + 'static>,
    ) -> jni::errors::Result<T> {
        if !env.exception_check() {
            throw(env, &Error::Io("internal error".into()))?;
        }
        Ok(T::default())
    }
}

fn throw(env: &mut Env<'_>, error: &Error) -> jni::errors::Result<()> {
    let text = JNIString::from(error.to_string());
    match error {
        Error::NotPaired => env.throw_new(jni_str!("dev/creso/edit/NotPairedException"), text),
        _ => env.throw_new(jni_str!("java/io/IOException"), text),
    }
}

/// Gives iroh the context it reads the DNS servers of the phone with.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_creso_edit_NativeSmart_start<'a>(
    mut env: EnvUnowned<'a>,
    _this: JObject<'a>,
    context: JObject<'a>,
) {
    env.with_env(|env| -> Result<(), Error> {
        let vm = env.get_java_vm()?.get_raw();
        let context = env.new_global_ref(&context)?.into_raw();
        // SAFETY: Kotlin calls this once per process. The context is the application, and its global reference is
        // never deleted.
        unsafe { iroh_dns::dns::install_android_jni_context(vm.cast(), context.cast()) };
        Ok(())
    })
    .resolve::<Throws>();
}

macro_rules! export {
    ($name:ident, |$env:ident $(, $arg:ident: $type:ty)*| -> $result:ty $body:block) => {
        #[unsafe(no_mangle)]
        pub extern "system" fn $name<'a>(
            mut env: EnvUnowned<'a>,
            _this: JObject<'a>,
            $($arg: $type),*
        ) -> $result {
            env.with_env(|$env| -> Result<$result, Error> { $body }).resolve::<Throws>()
        }
    };
}

fn text<'a>(env: &mut Env<'a>, text: Option<String>) -> Result<JString<'a>, Error> {
    Ok(match text {
        Some(text) => env.new_string(text)?,
        None => JString::null(),
    })
}

export!(
    Java_dev_creso_edit_NativeSmart_pair,
    |env, invitation: JString<'a>, label: JString<'a>, client_id: JString<'a>| -> JString<'a> {
        let (invitation, label) = (invitation.try_to_string(env)?, label.try_to_string(env)?);
        // Without an ID it is an empty text.
        let client_id = Some(client_id.try_to_string(env)?).filter(|id| !id.is_empty());
        let paired = computers::pair(&invitation, &label, client_id.as_deref())?;
        text(env, Some(paired))
    }
);

export!(
    Java_dev_creso_edit_NativeSmart_relayOf,
    |env, invitation: JString<'a>| -> JString<'a> {
        let invitation = invitation.try_to_string(env)?;
        text(env, computers::relay_of(&invitation))
    }
);

export!(
    Java_dev_creso_edit_NativeSmart_signOut,
    |env, access: JString<'a>| -> jboolean { computers::sign_out(&access.try_to_string(env)?) }
);

export!(Java_dev_creso_edit_NativeSmart_open, |env,
                                               access: JString<
    'a,
>|
 -> jlong {
    computers::open(&access.try_to_string(env)?)
});

export!(
    Java_dev_creso_edit_NativeSmart_nextEvent,
    |env, computer: jlong| -> JString<'a> { text(env, computers::next_event(computer)?) }
);

export!(
    Java_dev_creso_edit_NativeSmart_pathTo,
    |env, address: JString<'a>| -> JString<'a> {
        let address = address.try_to_string(env)?;
        text(env, computers::path_to(&address)?)
    }
);

export!(
    Java_dev_creso_edit_NativeSmart_useOnlyRelay,
    |_env, computer: jlong, only_relay: jboolean| -> () {
        computers::use_only_relay(computer, only_relay)
    }
);

export!(
    Java_dev_creso_edit_NativeSmart_networkChanged,
    |_env, computer: jlong| -> () { computers::network_changed(computer) }
);

export!(
    Java_dev_creso_edit_NativeSmart_release,
    |_env, computer: jlong| -> () { computers::release(computer) }
);

export!(Java_dev_creso_edit_NativeSmart_stream, |_env,
                                                 computer: jlong|
 -> jlong {
    computers::stream(computer)
});

export!(Java_dev_creso_edit_NativeSmart_connect, |_env,
                                                  stream: jlong|
 -> () {
    computers::connect(stream)
});

/// At most this much is copied at a time.
const CHUNK: usize = 64 * 1024;

// Returns how many bytes there are, -1 at the end, and -2 when nothing came in time.
export!(Java_dev_creso_edit_NativeSmart_read, |env,
                                               stream: jlong,
                                               into: JByteArray<
    'a,
>,
                                               offset: jint,
                                               length: jint,
                                               within_ms: jint|
 -> jint {
    let mut buffer = vec![0_u8; usize::try_from(length).unwrap_or_default().min(CHUNK)];
    let within = Duration::from_millis(u64::try_from(within_ms).unwrap_or_default());
    let count = match computers::read(stream, &mut buffer, within)? {
        Read::End => return Ok(-1),
        Read::TimedOut => return Ok(-2),
        Read::Bytes(count) => count,
    };
    let bytes: Vec<i8> = buffer
        .iter()
        .take(count)
        .map(|byte| byte.cast_signed())
        .collect();
    into.set_region(env, offset, &bytes)?;
    Ok(jint::try_from(count).unwrap_or(jint::MAX))
});

export!(Java_dev_creso_edit_NativeSmart_write, |env,
                                                stream: jlong,
                                                from: JByteArray<
    'a,
>,
                                                offset: jint,
                                                length: jint|
 -> () {
    let mut bytes = vec![0_i8; usize::try_from(length).unwrap_or_default()];
    from.get_region(env, offset, &mut bytes)?;
    let bytes: Vec<u8> = bytes.into_iter().map(i8::cast_unsigned).collect();
    computers::write(stream, &bytes)
});

export!(Java_dev_creso_edit_NativeSmart_end, |_env,
                                              stream: jlong|
 -> () {
    computers::end(stream);
    Ok(())
});
