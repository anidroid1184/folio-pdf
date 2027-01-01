//! Enlace mínimo con PDFium: solo las funciones que Folio usa, cargadas al arrancar.
#![allow(non_snake_case, clippy::too_many_arguments)]

use anyhow::{Context, Result, anyhow};
use libloading::Library;
use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
use std::path::PathBuf;
use std::sync::OnceLock;

pub type Ptr = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Matriz {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct RectF {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Tam {
    pub w: f32,
    pub h: f32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PuntoF {
    pub x: f32,
    pub y: f32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Cuad {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub x3: f32,
    pub y3: f32,
    pub x4: f32,
    pub y4: f32,
}
#[repr(C)]
pub struct Escritor {
    pub version: c_int,
    pub escribir: unsafe extern "C" fn(*mut Escritor, *const c_void, c_ulong) -> c_int,
    pub salida: Vec<u8>,
}
#[repr(C)]
pub struct Lector {
    pub largo: c_ulong,
    pub leer: unsafe extern "C" fn(*mut c_void, c_ulong, *mut u8, c_ulong) -> c_int,
    pub param: *mut c_void,
}
#[repr(C)]
pub struct Hora(pub [u16; 8]);

/// FPDF_FORMFILLINFO. Las llamadas opcionales que no usamos quedan en cero.
#[repr(C)]
pub struct InfoFormulario {
    pub version: c_int,
    pub release: Ptr,
    pub invalidate: unsafe extern "C" fn(Ptr, Ptr, f64, f64, f64, f64),
    pub output_rect: Ptr,
    pub set_cursor: unsafe extern "C" fn(Ptr, c_int),
    pub set_timer: unsafe extern "C" fn(Ptr, c_int, Ptr) -> c_int,
    pub kill_timer: unsafe extern "C" fn(Ptr, c_int),
    pub local_time: unsafe extern "C" fn(Ptr) -> Hora,
    pub on_change: Ptr,
    pub get_page: unsafe extern "C" fn(Ptr, Ptr, c_int) -> Ptr,
    pub get_current_page: unsafe extern "C" fn(Ptr, Ptr) -> Ptr,
    pub get_rotation: unsafe extern "C" fn(Ptr, Ptr) -> c_int,
    pub named_action: unsafe extern "C" fn(Ptr, *const c_char),
    pub text_focus: Ptr,
    pub do_uri: Ptr,
    pub do_goto: Ptr,
    pub resto: [Ptr; 24],
}

macro_rules! api {
    ($($n:ident($($t:ty),*) $(-> $r:ty)?;)*) => {
        pub struct Api { _lib: Library, $(pub $n: unsafe extern "C" fn($($t),*) $(-> $r)?,)* }
        impl Api {
            unsafe fn cargar(lib: Library) -> Result<Api> {
                unsafe {
                    $(let $n = *lib.get::<unsafe extern "C" fn($($t),*) $(-> $r)?>(concat!(stringify!($n), "\0").as_bytes())
                        .with_context(|| concat!("PDFium no tiene ", stringify!($n)))?;)*
                    Ok(Api { _lib: lib, $($n,)* })
                }
            }
        }
    };
}

api! {
    FPDF_InitLibrary();
    FPDF_LoadMemDocument64(*const c_void, usize, *const c_char) -> Ptr;
    FPDF_GetLastError() -> c_ulong;
    FPDF_CloseDocument(Ptr);
    FPDF_GetPageCount(Ptr) -> c_int;
    FPDF_LoadPage(Ptr, c_int) -> Ptr;
    FPDF_ClosePage(Ptr);
    FPDF_GetPageSizeByIndexF(Ptr, c_int, *mut Tam) -> c_int;
    FPDF_GetPageWidthF(Ptr) -> f32;
    FPDF_GetPageHeightF(Ptr) -> f32;
    FPDF_RenderPageBitmap(Ptr, Ptr, c_int, c_int, c_int, c_int, c_int, c_int);
    FPDFBitmap_CreateEx(c_int, c_int, c_int, *mut c_void, c_int) -> Ptr;
    FPDFBitmap_Destroy(Ptr);
    FPDFBitmap_GetBuffer(Ptr) -> *mut u8;
    FPDFBitmap_GetStride(Ptr) -> c_int;
    FPDFBitmap_GetWidth(Ptr) -> c_int;
    FPDFBitmap_GetHeight(Ptr) -> c_int;
    FPDFBitmap_GetFormat(Ptr) -> c_int;
    FPDF_PageToDevice(Ptr, c_int, c_int, c_int, c_int, c_int, f64, f64, *mut c_int, *mut c_int) -> c_int;
    FPDF_GetMetaText(Ptr, *const c_char, *mut c_void, c_ulong) -> c_ulong;
    FPDF_GetSignatureCount(Ptr) -> c_int;
    FPDF_GetFormType(Ptr) -> c_int;

    FPDFText_LoadPage(Ptr) -> Ptr;
    FPDFText_ClosePage(Ptr);
    FPDFText_CountChars(Ptr) -> c_int;
    FPDFText_GetUnicode(Ptr, c_int) -> c_uint;
    FPDFText_GetLooseCharBox(Ptr, c_int, *mut RectF) -> c_int;
    FPDFText_GetTextObject(Ptr, c_int) -> Ptr;
    FPDFText_IsGenerated(Ptr, c_int) -> c_int;

    FPDFPage_GetRotation(Ptr) -> c_int;
    FPDFPage_SetRotation(Ptr, c_int);
    FPDFPage_CountObjects(Ptr) -> c_int;
    FPDFPage_GetObject(Ptr, c_int) -> Ptr;
    FPDFPage_InsertObject(Ptr, Ptr) -> c_int;
    FPDFPage_InsertObjectAtIndex(Ptr, Ptr, usize) -> c_int;
    FPDFPage_RemoveObject(Ptr, Ptr) -> c_int;
    FPDFPage_GenerateContent(Ptr) -> c_int;
    FPDFPageObj_Destroy(Ptr);
    FPDFPageObj_GetType(Ptr) -> c_int;
    FPDFPageObj_GetBounds(Ptr, *mut f32, *mut f32, *mut f32, *mut f32) -> c_int;
    FPDFPageObj_Transform(Ptr, f64, f64, f64, f64, f64, f64);
    FPDFPageObj_TransformClipPath(Ptr, f64, f64, f64, f64, f64, f64);
    FPDFPageObj_GetMatrix(Ptr, *mut Matriz) -> c_int;
    FPDFPageObj_SetMatrix(Ptr, *const Matriz) -> c_int;
    FPDFPageObj_GetFillColor(Ptr, *mut c_uint, *mut c_uint, *mut c_uint, *mut c_uint) -> c_int;
    FPDFPageObj_SetFillColor(Ptr, c_uint, c_uint, c_uint, c_uint) -> c_int;
    FPDFPageObj_SetStrokeColor(Ptr, c_uint, c_uint, c_uint, c_uint) -> c_int;
    FPDFPageObj_SetStrokeWidth(Ptr, f32) -> c_int;
    FPDFPageObj_SetLineCap(Ptr, c_int) -> c_int;
    FPDFPageObj_SetLineJoin(Ptr, c_int) -> c_int;
    FPDFPageObj_SetBlendMode(Ptr, *const c_char);
    FPDFPageObj_CreateNewPath(f32, f32) -> Ptr;
    FPDFPath_LineTo(Ptr, f32, f32) -> c_int;
    FPDFPath_SetDrawMode(Ptr, c_int, c_int) -> c_int;
    FPDFPageObj_NewImageObj(Ptr) -> Ptr;
    FPDFImageObj_LoadJpegFileInline(*mut Ptr, c_int, Ptr, *mut Lector) -> c_int;
    FPDFImageObj_SetBitmap(*mut Ptr, c_int, Ptr, Ptr) -> c_int;
    FPDFImageObj_GetRenderedBitmap(Ptr, Ptr, Ptr) -> Ptr;
    FPDFImageObj_GetBitmap(Ptr) -> Ptr;
    FPDFImageObj_GetImagePixelSize(Ptr, *mut c_uint, *mut c_uint) -> c_int;
    FPDFPageObj_CreateTextObj(Ptr, Ptr, f32) -> Ptr;
    FPDFText_SetText(Ptr, *const u16) -> c_int;
    FPDFText_LoadFont(Ptr, *const u8, u32, c_int, c_int) -> Ptr;
    FPDFText_LoadStandardFont(Ptr, *const c_char) -> Ptr;
    FPDFFont_Close(Ptr);
    FPDFTextObj_GetFont(Ptr) -> Ptr;
    FPDFTextObj_GetFontSize(Ptr, *mut f32) -> c_int;
    FPDFTextObj_SetTextRenderMode(Ptr, c_int) -> c_int;
    FPDFTextObj_GetTextRenderMode(Ptr) -> c_int;
    FPDFFont_GetBaseFontName(Ptr, *mut c_char, usize) -> usize;
    FPDFFont_GetFlags(Ptr) -> c_int;
    FPDFFont_GetWeight(Ptr) -> c_int;

    FPDF_CreateNewDocument() -> Ptr;
    FPDFPage_New(Ptr, c_int, f64, f64) -> Ptr;
    FPDFPage_Delete(Ptr, c_int);
    FPDF_MovePages(Ptr, *const c_int, c_ulong, c_int) -> c_int;
    FPDF_ImportPagesByIndex(Ptr, Ptr, *const c_int, c_ulong, c_int) -> c_int;
    FPDF_SaveAsCopy(Ptr, *mut Escritor, c_ulong) -> c_int;
    FPDFPage_Flatten(Ptr, c_int) -> c_int;

    FPDFPage_CreateAnnot(Ptr, c_int) -> Ptr;
    FPDFPage_GetAnnotCount(Ptr) -> c_int;
    FPDFPage_GetAnnot(Ptr, c_int) -> Ptr;
    FPDFPage_RemoveAnnot(Ptr, c_int) -> c_int;
    FPDFPage_CloseAnnot(Ptr);
    FPDFAnnot_GetSubtype(Ptr) -> c_int;
    FPDFAnnot_SetColor(Ptr, c_int, c_uint, c_uint, c_uint, c_uint) -> c_int;
    FPDFAnnot_GetColor(Ptr, c_int, *mut c_uint, *mut c_uint, *mut c_uint, *mut c_uint) -> c_int;
    FPDFAnnot_SetRect(Ptr, *const RectF) -> c_int;
    FPDFAnnot_GetRect(Ptr, *mut RectF) -> c_int;
    FPDFAnnot_AppendAttachmentPoints(Ptr, *const Cuad) -> c_int;
    FPDFAnnot_CountAttachmentPoints(Ptr) -> usize;
    FPDFAnnot_GetAttachmentPoints(Ptr, usize, *mut Cuad) -> c_int;
    FPDFAnnot_SetStringValue(Ptr, *const c_char, *const u16) -> c_int;
    FPDFAnnot_GetStringValue(Ptr, *const c_char, *mut u16, c_ulong) -> c_ulong;
    FPDFAnnot_GetAP(Ptr, c_int, *mut u16, c_ulong) -> c_ulong;
    FPDFAnnot_AddInkStroke(Ptr, *const PuntoF, usize) -> c_int;
    FPDFAnnot_GetInkListCount(Ptr) -> c_ulong;
    FPDFAnnot_GetInkListPath(Ptr, c_ulong, *mut PuntoF, c_ulong) -> c_ulong;
    FPDFAnnot_SetBorder(Ptr, f32, f32, f32) -> c_int;
    FPDFAnnot_SetFlags(Ptr, c_int) -> c_int;

    FPDFBookmark_GetFirstChild(Ptr, Ptr) -> Ptr;
    FPDFBookmark_GetNextSibling(Ptr, Ptr) -> Ptr;
    FPDFBookmark_GetTitle(Ptr, *mut c_void, c_ulong) -> c_ulong;
    FPDFBookmark_GetDest(Ptr, Ptr) -> Ptr;
    FPDFBookmark_GetAction(Ptr) -> Ptr;
    FPDFDest_GetDestPageIndex(Ptr, Ptr) -> c_int;
    FPDFLink_GetLinkAtPoint(Ptr, f64, f64) -> Ptr;
    FPDFLink_GetDest(Ptr, Ptr) -> Ptr;
    FPDFLink_GetAction(Ptr) -> Ptr;
    FPDFAction_GetURIPath(Ptr, Ptr, *mut c_void, c_ulong) -> c_ulong;
    FPDFAction_GetDest(Ptr, Ptr) -> Ptr;

    FPDFDOC_InitFormFillEnvironment(Ptr, *mut InfoFormulario) -> Ptr;
    FPDFDOC_ExitFormFillEnvironment(Ptr);
    FPDF_FFLDraw(Ptr, Ptr, Ptr, c_int, c_int, c_int, c_int, c_int, c_int);
    FORM_OnAfterLoadPage(Ptr, Ptr);
    FORM_OnBeforeClosePage(Ptr, Ptr);
    FORM_OnMouseMove(Ptr, Ptr, c_int, f64, f64) -> c_int;
    FORM_OnLButtonDown(Ptr, Ptr, c_int, f64, f64) -> c_int;
    FORM_OnLButtonUp(Ptr, Ptr, c_int, f64, f64) -> c_int;
    FORM_SelectAllText(Ptr, Ptr) -> c_int;
    FORM_ReplaceSelection(Ptr, Ptr, *const u16);
    FORM_SetIndexSelected(Ptr, Ptr, c_int, c_int) -> c_int;
    FORM_ForceToKillFocus(Ptr) -> c_int;
    FPDFAnnot_GetFormFieldType(Ptr, Ptr) -> c_int;
    FPDFAnnot_GetFormFieldFlags(Ptr, Ptr) -> c_int;
    FPDFAnnot_GetFormFieldValue(Ptr, Ptr, *mut u16, c_ulong) -> c_ulong;
    FPDFAnnot_GetFormFieldName(Ptr, Ptr, *mut u16, c_ulong) -> c_ulong;
    FPDFAnnot_GetFormFieldAlternateName(Ptr, Ptr, *mut u16, c_ulong) -> c_ulong;
    FPDFAnnot_IsChecked(Ptr, Ptr) -> c_int;
    FPDFAnnot_GetOptionCount(Ptr, Ptr) -> c_int;
    FPDFAnnot_GetOptionLabel(Ptr, Ptr, c_int, *mut u16, c_ulong) -> c_ulong;
}

static API: OnceLock<std::result::Result<Api, String>> = OnceLock::new();

fn rutas() -> Vec<PathBuf> {
    let mut r = vec![];
    if let Some(p) = std::env::var_os("FOLIO_PDFIUM") {
        r.push(PathBuf::from(p));
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.to_path_buf())) {
        r.push(dir.join("libpdfium.so"));
        r.push(dir.join("../lib/folio-pdf/libpdfium.so"));
    }
    r.push("/usr/lib/folio-pdf/libpdfium.so".into());
    r.push(concat!(env!("CARGO_MANIFEST_DIR"), "/../vendor/pdfium/lib/libpdfium.so").into());
    r
}

/// PDFium no admite varios hilos: todo lo que llame aquí debe correr en un solo hilo a la vez.
pub fn api() -> Result<&'static Api> {
    API.get_or_init(|| {
        let ruta = rutas()
            .into_iter()
            .find(|p| p.exists())
            .ok_or("No encuentro libpdfium.so. Instala Folio con su .deb o corre ./preparar.sh")?;
        unsafe {
            let lib = Library::new(ruta.to_string_lossy().into_owned()).map_err(|e| e.to_string())?;
            let api = Api::cargar(lib).map_err(|e| e.to_string())?;
            (api.FPDF_InitLibrary)();
            Ok(api)
        }
    })
    .as_ref()
    .map_err(|e| anyhow!("{e}"))
}

/// Texto UTF-16 terminado en cero, como lo pide PDFium.
pub fn ancho(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Lee un texto UTF-16 con la convención de PDFium: primero el largo en bytes, luego los datos.
pub fn leer_ancho(f: impl Fn(*mut u16, c_ulong) -> c_ulong) -> String {
    let n = f(std::ptr::null_mut(), 0) as usize;
    if n < 2 {
        return String::new();
    }
    let mut v = vec![0u16; n / 2];
    f(v.as_mut_ptr(), n as c_ulong);
    String::from_utf16_lossy(&v).trim_end_matches('\0').to_string()
}
