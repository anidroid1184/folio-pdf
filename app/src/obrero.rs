//! El hilo de PDFium. La ventana nunca espera: pide un trabajo y sigue respondiendo.
//! Lo urgente (lo que se está viendo) pasa antes que las miniaturas y las búsquedas.

use anyhow::{Result, anyhow};
use motor::pdf::Documento;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};

pub type Docs = HashMap<u64, Documento>;
type Tarea = Box<dyn FnOnce(&mut Docs) + Send>;

#[derive(Default)]
struct Cola {
    filas: Mutex<[VecDeque<Tarea>; 2]>,
    hay: Condvar,
}

static COLA: LazyLock<Arc<Cola>> = LazyLock::new(|| {
    let c = Arc::new(Cola::default());
    let mia = c.clone();
    std::thread::Builder::new().name("pdf".into()).spawn(move || {
        let mut docs = Docs::new();
        loop {
            let mut f = mia.filas.lock().unwrap();
            let t = loop {
                if let Some(t) = f[0].pop_front().or_else(|| f[1].pop_front()) {
                    break t;
                }
                f = mia.hay.wait(f).unwrap();
            };
            drop(f);
            // Un fallo en un documento no debe dejar sin motor a los demás.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t(&mut docs)));
        }
    }).expect("no se pudo crear el hilo del motor");
    c
});

pub fn nuevo_id() -> u64 {
    static N: AtomicU64 = AtomicU64::new(1);
    N.fetch_add(1, Ordering::Relaxed)
}

async fn enviar<T: Send + 'static>(fila: usize, f: impl FnOnce(&mut Docs) -> Result<T> + Send + 'static) -> Result<T> {
    let (tx, rx) = async_channel::bounded(1);
    COLA.filas.lock().unwrap()[fila].push_back(Box::new(move |d| {
        let _ = tx.send_blocking(f(d));
    }));
    COLA.hay.notify_one();
    rx.recv().await.unwrap_or_else(|_| Err(anyhow!("El motor falló con este documento")))
}

pub async fn pedir<T: Send + 'static>(f: impl FnOnce(&mut Docs) -> Result<T> + Send + 'static) -> Result<T> {
    enviar(0, f).await
}

/// Para lo que puede esperar.
pub async fn despacio<T: Send + 'static>(f: impl FnOnce(&mut Docs) -> Result<T> + Send + 'static) -> Result<T> {
    enviar(1, f).await
}

pub fn doc(d: &mut Docs, id: u64) -> Result<&mut Documento> {
    d.get_mut(&id).ok_or_else(|| anyhow!("El documento ya se cerró"))
}

pub fn cerrar(id: u64) {
    gtk::glib::spawn_future_local(async move {
        let _ = despacio(move |d| {
            d.remove(&id);
            Ok(())
        }).await;
    });
}
