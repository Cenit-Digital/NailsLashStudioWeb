//! Confirmar una reserva con dobles (port de `api/src/reservar.test.ts`).

use std::sync::Arc;
use std::sync::atomic::Ordering;

use app::reservar::{Dependencias, reservar};
use app::servicios::{Avisos, Candado, ErrorServicio, EventoNuevo, Google, Turnstile};
use app::testing::{
    AvisosEnMemoria, CALENDARIOS, CandadoEnMemoria, ConsultaOcupacion, CorreoEnviado, GoogleEnMemoria, SinCandado,
    TurnstileDoble, ajustes,
};
use dominio::mensajes::Correo;
use dominio::reserva::{Cita, Preparada, Resultado};
use dominio::validacion::validar_reserva;
use jiff::Timestamp;
use serde_json::{Value, json};

const CLAVE: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
const ID_EVENTO: &str = "cita0f8fad5bd9cb469fa16570867728950e";

/// Viernes 30-oct-2026 a las 11:00 de Madrid: el reloj del SERVIDOR.
const AHORA: Timestamp = Timestamp::constant(1_793_354_400, 0);

/// El resumen de @s20: «Manicura · Uña Mediana», martes 3-nov a las 10:00 (09:00Z), a nombre de Ana.
fn valida(cambios: &Value) -> Preparada {
    let mut cuerpo = json!({
        "opcion": "manicura-rusa-m",
        "inicio": "2026-11-03T09:00:00.000Z",
        "nombre": "Ana",
        "telefono": "611 22 33 44",
        "email": "ana@mail.es",
        "clave": CLAVE,
        "turnstile": "token",
    });
    if let (Some(base), Some(cambios)) = (cuerpo.as_object_mut(), cambios.as_object()) {
        base.extend(cambios.clone());
    }
    match validar_reserva(&cuerpo).map(Preparada::new) {
        Ok(Some(preparada)) => preparada,
        Ok(None) => panic!("inicio sin instante"),
        Err(error) => panic!("{error}"),
    }
}

struct Montaje {
    google: Arc<GoogleEnMemoria>,
    candado: Arc<CandadoEnMemoria>,
    turnstile: Arc<TurnstileDoble>,
    avisos: Arc<AvisosEnMemoria>,
    deps: Dependencias,
}

fn montar(calendarios: &[&str]) -> Montaje {
    let google = Arc::new(GoogleEnMemoria::new(calendarios));
    let candado = Arc::new(CandadoEnMemoria::default());
    let turnstile = Arc::new(TurnstileDoble::default());
    let avisos = Arc::new(AvisosEnMemoria::default());
    let deps = Dependencias {
        google: Arc::clone(&google) as Arc<dyn Google>,
        candado: Arc::clone(&candado) as Arc<dyn Candado>,
        turnstile: Arc::clone(&turnstile) as Arc<dyn Turnstile>,
        avisos: Arc::clone(&avisos) as Arc<dyn Avisos>,
        ajustes: Arc::new(ajustes(calendarios)),
    };
    Montaje {
        google,
        candado,
        turnstile,
        avisos,
        deps,
    }
}

fn cita() -> Cita {
    Cita {
        opcion: "manicura-rusa-m".into(),
        inicio: "2026-11-03T09:00:00.000Z".into(),
        fin: "2026-11-03T10:00:00.000Z".into(),
    }
}

#[laravel::test]
async fn s20_crea_en_la_trabajadora_1_el_evento_de_10_a_11_con_su_titulo() {
    let m = montar(&CALENDARIOS);
    let resultado = reservar(&valida(&json!({})), Some("203.0.113.7"), AHORA, &m.deps).await;
    assert_eq!(resultado, Ok(Resultado::Creada(cita())));

    let eventos = m.google.eventos();
    assert_eq!(eventos.len(), 1);
    let (calendario, evento) = &eventos[0];
    assert_eq!(calendario, "trabajadora-1");
    assert!(evento.descripcion.contains("Teléfono: 611 22 33 44"));
    assert_eq!(
        *evento,
        EventoNuevo {
            id: ID_EVENTO.into(),
            titulo: "Manicura · Manicura Completa con Base Proteínica (Técnica Rusa) (Uña Mediana) — Ana".into(),
            descripcion: evento.descripcion.clone(),
            inicio: "2026-11-03T09:00:00.000Z".into(),
            fin: "2026-11-03T10:00:00.000Z".into(),
            clave: CLAVE.into(),
            opcion: "manicura-rusa-m".into(),
        }
    );
}

#[laravel::test]
async fn revalida_solo_el_hueco_pedido_en_todos_los_calendarios_y_dentro_del_bloqueo_del_dia() {
    let m = montar(&CALENDARIOS);
    reservar(&valida(&json!({})), None, AHORA, &m.deps).await.unwrap();
    assert_eq!(m.candado.dias(), ["2026-11-03"]);
    assert_eq!(
        m.google.consultas(),
        [ConsultaOcupacion {
            calendarios: vec!["trabajadora-1".into(), "trabajadora-2".into()],
            desde: "2026-11-03T09:00:00.000Z".into(),
            hasta: "2026-11-03T10:00:00.000Z".into(),
        }]
    );
}

#[laravel::test]
async fn el_dia_del_bloqueo_es_el_de_madrid_no_el_de_utc() {
    let m = montar(&CALENDARIOS);
    // Las 00:30 del miércoles 4 en Madrid son las 23:30Z del martes 3: fuera de horario, pero el bloqueo es del día 4.
    reservar(
        &valida(&json!({"inicio": "2026-11-03T23:30:00.000Z"})),
        None,
        AHORA,
        &m.deps,
    )
    .await
    .unwrap();
    assert_eq!(m.candado.dias(), ["2026-11-04"]);
}

#[laravel::test]
async fn si_la_trabajadora_1_esta_ocupada_se_asigna_la_2() {
    let m = montar(&CALENDARIOS);
    m.google.ocupar(
        "trabajadora-1",
        &[("2026-11-03T10:00:00+01:00", "2026-11-03T11:00:00+01:00")],
    );
    reservar(&valida(&json!({})), None, AHORA, &m.deps).await.unwrap();
    let calendarios: Vec<String> = m.google.eventos().into_iter().map(|(c, _)| c).collect();
    assert_eq!(calendarios, ["trabajadora-2"]);
}

#[laravel::test]
async fn s21_envia_el_email_a_la_clienta_y_al_salon_con_reply_to_de_la_clienta() {
    let m = montar(&CALENDARIOS);
    reservar(&valida(&json!({})), None, AHORA, &m.deps).await.unwrap();

    let correos = m.google.correos();
    assert_eq!(correos.len(), 2);
    let [a_la_clienta, al_salon] = [&correos[0], &correos[1]];
    assert_eq!(a_la_clienta.para, "ana@mail.es");
    assert_eq!(
        a_la_clienta.correo.asunto,
        "Cita confirmada: martes 3 de noviembre a las 10:00"
    );
    assert!(a_la_clienta.correo.texto.contains("llama al salón: 625 22 33 66"));
    assert_eq!(a_la_clienta.responder_a, None);
    assert_eq!(
        *al_salon,
        CorreoEnviado {
            para: "salon@nails.es".into(),
            correo: Correo {
                asunto: "Nueva cita web: Ana, martes 3 de noviembre a las 10:00".into(),
                texto: al_salon.correo.texto.clone(),
            },
            responder_a: Some("ana@mail.es".into()),
        }
    );
    assert!(al_salon.correo.texto.contains("Email: ana@mail.es"));
}

#[laravel::test]
async fn si_el_email_falla_la_cita_sigue_creada_y_se_avisa_en_el_log_sin_datos_personales() {
    let m = montar(&CALENDARIOS);
    m.google.falla_correo.store(true, Ordering::SeqCst);
    let resultado = reservar(&valida(&json!({})), None, AHORA, &m.deps).await;

    assert_eq!(resultado, Ok(Resultado::Creada(cita())));
    assert_eq!(m.google.eventos().len(), 1);
    let aviso = format!("email de confirmación no enviado ({ID_EVENTO}): smtp caído");
    assert_eq!(m.avisos.mensajes(), [aviso.clone(), aviso]);
}

#[laravel::test]
async fn s22_si_la_hora_esta_ocupada_en_todos_los_calendarios_no_crea_nada_ni_envia_emails() {
    let m = montar(&CALENDARIOS);
    let ocupado = [("2026-11-03T09:30:00Z", "2026-11-03T10:30:00Z")];
    m.google.ocupar("trabajadora-1", &ocupado);
    m.google.ocupar("trabajadora-2", &ocupado);

    let resultado = reservar(&valida(&json!({})), None, AHORA, &m.deps).await;
    assert_eq!(resultado, Ok(Resultado::HoraOcupada));
    assert_eq!(m.google.eventos().len(), 0);
    assert_eq!(m.google.correos().len(), 0);
}

#[laravel::test]
async fn s22_con_menos_de_2_h_de_antelacion_segun_el_reloj_del_servidor_la_hora_ya_no_vale() {
    let m = montar(&CALENDARIOS);
    // 2026-11-03T07:30:00.000Z
    let tarde = Timestamp::constant(1_793_691_000, 0);
    let resultado = reservar(&valida(&json!({})), None, tarde, &m.deps).await;
    assert_eq!(resultado, Ok(Resultado::HoraOcupada));
    assert_eq!(m.google.eventos().len(), 0);
}

#[laravel::test]
async fn s22_si_el_insert_choca_con_un_id_ya_existente_409_tampoco_se_confirma() {
    let m = montar(&CALENDARIOS);
    m.google.sin_busqueda.store(true, Ordering::SeqCst);
    let previo = EventoNuevo {
        id: ID_EVENTO.into(),
        titulo: "t".into(),
        descripcion: "d".into(),
        inicio: "2026-11-04T09:00:00.000Z".into(),
        fin: "2026-11-04T10:00:00.000Z".into(),
        clave: CLAVE.into(),
        opcion: "manicura-rusa-m".into(),
    };
    assert_eq!(m.google.insertar_evento("trabajadora-1", &previo).await, Ok(true));

    let resultado = reservar(&valida(&json!({})), None, AHORA, &m.deps).await;
    assert_eq!(resultado, Ok(Resultado::HoraOcupada));
    assert_eq!(m.google.correos().len(), 0);
}

#[laravel::test]
async fn s24_la_misma_clave_otra_vez_devuelve_la_misma_cita_sin_crear_otro_evento_ni_otro_email() {
    let m = montar(&CALENDARIOS);
    reservar(&valida(&json!({})), None, AHORA, &m.deps).await.unwrap();
    let segunda = reservar(&valida(&json!({})), None, AHORA, &m.deps).await;

    assert_eq!(segunda, Ok(Resultado::Repetida(cita())));
    assert_eq!(m.google.eventos().len(), 1);
    assert_eq!(m.google.correos().len(), 2);
    assert_eq!(m.avisos.mensajes(), [format!("reserva repetida ({ID_EVENTO})")]);
}

#[laravel::test]
async fn s24_dos_clics_a_la_vez_crean_un_solo_evento() {
    let m = montar(&CALENDARIOS);
    m.google.espera_ms.store(20, Ordering::SeqCst);
    let (a, b) = (valida(&json!({})), valida(&json!({})));
    let (primero, segundo) = tokio::join!(reservar(&a, None, AHORA, &m.deps), reservar(&b, None, AHORA, &m.deps));
    let mut tipos = [tipo(&primero), tipo(&segundo)];
    tipos.sort_unstable();
    assert_eq!(tipos, ["creada", "repetida"]);
    assert_eq!(m.google.eventos().len(), 1);
}

#[laravel::test]
async fn una_clave_ya_usada_con_otra_opcion_se_rechaza() {
    let m = montar(&CALENDARIOS);
    reservar(&valida(&json!({})), None, AHORA, &m.deps).await.unwrap();
    let otra = reservar(&valida(&json!({"opcion": "manicura-rusa-s"})), None, AHORA, &m.deps).await;
    assert_eq!(otra, Ok(Resultado::ClaveReutilizada));
    assert_eq!(m.google.eventos().len(), 1);
}

#[laravel::test]
async fn una_clave_ya_usada_con_otro_inicio_se_rechaza() {
    let m = montar(&CALENDARIOS);
    reservar(&valida(&json!({})), None, AHORA, &m.deps).await.unwrap();
    let otra = reservar(
        &valida(&json!({"inicio": "2026-11-03T10:00:00.000Z"})),
        None,
        AHORA,
        &m.deps,
    )
    .await;
    assert_eq!(otra, Ok(Resultado::ClaveReutilizada));
    assert_eq!(m.google.eventos().len(), 1);
}

#[laravel::test]
async fn s26_sin_turnstile_valido_no_se_consulta_google_ni_se_crea_nada() {
    let m = montar(&CALENDARIOS);
    m.turnstile.pasa.store(false, Ordering::SeqCst);

    let resultado = reservar(&valida(&json!({})), Some("203.0.113.7"), AHORA, &m.deps).await;
    assert_eq!(resultado, Ok(Resultado::Verificacion));
    assert_eq!(
        m.turnstile.llamadas(),
        [("token".to_owned(), Some("203.0.113.7".to_owned()), CLAVE.to_owned())]
    );
    assert_eq!(m.candado.dias().len(), 0);
    assert_eq!(m.google.consultas().len(), 0);
    assert_eq!(m.google.eventos().len(), 0);
}

#[laravel::test]
async fn s25_si_google_falla_el_error_sube_y_no_se_crea_nada() {
    let m = montar(&CALENDARIOS);
    m.google.fallar_ocupacion("google freeBusy: HTTP 503");
    let resultado = reservar(&valida(&json!({})), None, AHORA, &m.deps).await;
    assert_eq!(resultado, Err(ErrorServicio("google freeBusy: HTTP 503".into())));
    assert_eq!(m.google.eventos().len(), 0);
}

fn tipo(resultado: &Result<Resultado, ErrorServicio>) -> &'static str {
    match resultado {
        Ok(Resultado::Creada(_)) => "creada",
        Ok(Resultado::Repetida(_)) => "repetida",
        Ok(Resultado::HoraOcupada) => "hora-ocupada",
        Ok(Resultado::Verificacion) => "verificacion",
        Ok(Resultado::ClaveReutilizada) => "clave-reutilizada",
        Err(_) => "error",
    }
}

const OTRA_CLAVE: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";

#[laravel::test]
async fn s23_logica_con_una_trabajadora_y_dos_clientas_a_la_vez_una_sola_cita() {
    let m = montar(&["trabajadora-1"]);
    m.google.espera_ms.store(20, Ordering::SeqCst);
    let (ana, bea) = (
        valida(&json!({})),
        valida(&json!({"clave": OTRA_CLAVE, "nombre": "Bea"})),
    );
    let (a, b) = tokio::join!(
        reservar(&ana, None, AHORA, &m.deps),
        reservar(&bea, None, AHORA, &m.deps)
    );
    let mut tipos = [tipo(&a), tipo(&b)];
    tipos.sort_unstable();
    assert_eq!(tipos, ["creada", "hora-ocupada"]);
    assert_eq!(m.google.eventos().len(), 1);
}

#[laravel::test]
async fn s23_control_sin_bloqueo_el_mismo_caso_crea_dos_citas_solapadas() {
    let m = montar(&["trabajadora-1"]);
    m.google.espera_ms.store(20, Ordering::SeqCst);
    let deps = Dependencias {
        candado: Arc::new(SinCandado),
        ..m.deps.clone()
    };
    let (ana, otra) = (valida(&json!({})), valida(&json!({"clave": OTRA_CLAVE})));
    let _ = tokio::join!(reservar(&ana, None, AHORA, &deps), reservar(&otra, None, AHORA, &deps));
    assert_eq!(m.google.eventos().len(), 2);
}
