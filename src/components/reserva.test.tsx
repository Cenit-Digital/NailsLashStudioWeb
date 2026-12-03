import { readFileSync } from 'node:fs'

import { fireEvent, render, screen } from '@testing-library/react'
import { renderToString } from 'react-dom/server'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { Reserva } from './Reserva'
import { claveBurbuja, desplazarAlFinal, mensajeReserva } from './reserva-logica'

/**
 * Sección `#reserva` — la columna izquierda RESTAURADA al diseño (prototipo Opción-1-Rosa, L248-256)
 * y el chat guiado de la derecha, que se mantiene. Contrato: features/reserva_chat.feature.
 *
 * REGLAS DURAS aplicadas aquí:
 *  · Lo HORNEADO (contenido estático, SSR sin JS) se asevera sobre `renderToString(<Reserva />)` —EL
 *    MISMO mecanismo que usa vite-react-ssg para prerenderizar—; el estado POST-hidratación (chat en
 *    marcha, ausencia del calendario) sobre jsdom con `render` + `fireEvent`.
 *  · ANTI-TAUTOLOGÍA: todo literal esperado va ESCRITO A MANO. JAMÁS se importa `TELEFONO`, `waHref`,
 *    `telHref`, `FLUJO_CHAT` ni `RESERVA_WHATSAPP_TEXTO` como valor ESPERADO, ni se re-ejecuta
 *    `waHref(...)` para compararlo con su propio resultado.
 *  · El HOST de WhatsApp NO se asevera (A-10 de F-02): se verifica a mano en Android, iOS y Web.
 *  · Se consulta por ROL, NOMBRE accesible, TEXTO o `data-*` — JAMÁS con `toHaveClass` (css:false).
 *  · @s21 (las cinco puertas del build) NO se re-testea aquí: lo cubren los tests build-based ya
 *    existentes del repo (p. ej. `src/pages/home-horneado.test.ts`); esta sesión no añade otro build.
 */
// Antetítulo retirado el 03-12-2026 (#56, Impeccable kicker-above-heading).
const ANTETITULO_RETIRADO = 'Reserva rápida'
const TITULO = '¿Prefieres reservar por chat?'
const PARRAFO =
  'Elige servicio, día y franja horaria con nuestro asistente y te confirmamos la hora exacta por WhatsApp.'
const ENLACE_WA = 'WhatsApp'
const ENLACE_TEL = 'Llamar al estudio'
// [ENMIENDA F-23] El chat es Nailbot: literales A MANO de nailbot_chat_compartido.feature @s3 y @s6.
const SALUDO =
  '¡Hola! Soy Nailbot 💅, el asistente automático de Nails Lash Studio. ¿Qué te apetece reservar?'
const PREGUNTA_DIA = '¡Me encanta! ¿Qué día te viene mejor?'
const RESUMEN_MARTA =
  '¡Gracias, Marta! ✨ Tu solicitud: Uñas · Entre semana · Por la mañana. Envíasela al salón por WhatsApp con el enlace de abajo y allí te confirmarán la hora exacta.'
const RUTA_TSX = 'src/components/Reserva.tsx'

function bytesTsx(): string {
  return readFileSync(RUTA_TSX, 'utf8')
}

/** Las burbujas del hilo, en orden, por su atributo `data-de` (@s19). */
function burbujasDe(container: HTMLElement): HTMLElement[] {
  return [...container.querySelectorAll<HTMLElement>('[data-de]')]
}

/** Avanza el chat hasta el cuarto paso (nombre) con Uñas · Entre semana · Por la mañana. */
function avanzarHastaElNombre(): void {
  fireEvent.click(screen.getByRole('button', { name: 'Uñas' }))
  fireEvent.click(screen.getByRole('button', { name: 'Entre semana' }))
  fireEvent.click(screen.getByRole('button', { name: 'Por la mañana' }))
}

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('@s1 la columna izquierda hornea el h2 con su id intacto y el párrafo del diseño, sin antetítulo', () => {
  it('@s1 hay UNA <section aria-labelledby="reserva-titulo"> y UN <h2 id="reserva-titulo"> con el texto del diseño', () => {
    const horneado = renderToString(<Reserva />)

    expect((horneado.match(/<section/g) ?? []).length).toBe(1)
    expect(horneado).toContain('aria-labelledby="reserva-titulo"')
    expect((horneado.match(/<h2[\s>]/g) ?? []).length).toBe(1)
    // 🔴 El id NO cambia (puerta 5: igualdad de conjuntos nav↔secciones); cambia el TEXTO.
    expect(horneado).toMatch(
      /<h2[^>]*id="reserva-titulo"[^>]*>¿Prefieres reservar por chat\?<\/h2>/,
    )
  })

  it('@s1 sobre el h2 ya no va el antetítulo «Reserva rápida» y bajo él sigue el párrafo VERBATIM del prototipo', () => {
    const horneado = renderToString(<Reserva />)

    expect(horneado).not.toContain(ANTETITULO_RETIRADO)
    expect(horneado).not.toContain('demo-eyebrow')
    expect(horneado).toContain(PARRAFO)
  })

  it('@s1 la <section> viste demo-seccion demo-seccion--alt y la rejilla demo-contenedor (las clases del diseño)', () => {
    // Clases GLOBALES literales (no del módulo CSS) → SÍ observables bajo css:false. Se lee el
    // atributo class del horneado (patrón equipo.test.tsx / remate de contacto), sin toHaveClass.
    // Matan los dos mutantes que VACÍAN el className de la sección y del contenedor (deuda de
    // mutación 2026-07-23): sin ellas la sección pierde el fondo alterno y el ancho del contenedor.
    const horneado = renderToString(<Reserva />)
    const seccion = /<section[^>]*class="([^"]*)"/.exec(horneado)
    const contenedor = /<div class="([^"]*)"/.exec(horneado)

    expect(seccion, 'la <section> no lleva atributo class').not.toBeNull()
    expect(seccion?.[1]).toContain('demo-seccion')
    expect(seccion?.[1]).toContain('demo-seccion--alt')
    expect(contenedor, 'la rejilla no lleva atributo class').not.toBeNull()
    expect(contenedor?.[1]).toContain('demo-contenedor')
  })

  it('@s1 la sección no aporta ningún <h1> y NO queda rastro del copy anterior', () => {
    const horneado = renderToString(<Reserva />)

    expect((horneado.match(/<h1[\s>]/g) ?? []).length).toBe(0)
    expect(horneado).not.toContain('Pide tu cita en un momento')
    expect(horneado).not.toContain(
      'Elige servicio, día y franja, y te llevamos a WhatsApp con el mensaje listo.',
    )
  })
})

describe('@s2 la sección ofrece EXACTAMENTE dos enlaces, en el orden del diseño', () => {
  it('@s2 hay dos role="link": «WhatsApp» primero y «Llamar al estudio» después', () => {
    render(<Reserva />)
    const enlaces = screen.getAllByRole('link')

    // «EXACTAMENTE dos» es lo que mata al mutante que resucita un tercer botón (el «Reservar por
    // WhatsApp» del mini-calendario). El chat de la derecha no aporta ningún enlace.
    expect(enlaces).toHaveLength(2)
    expect(enlaces[0]).toHaveAccessibleName(ENLACE_WA)
    expect(enlaces[1]).toHaveAccessibleName(ENLACE_TEL)
  })

  it('@s2 el texto VISIBLE de cada enlace coincide con su nombre accesible (SC 2.5.3 «Label in Name»)', () => {
    render(<Reserva />)
    const enlaces = screen.getAllByRole('link')

    expect(enlaces[0].textContent).toBe(ENLACE_WA)
    expect(enlaces[1].textContent).toBe(ENLACE_TEL)
  })

  it('@s2 ninguno de los dos abre pestaña nueva: sin target="_blank"', () => {
    render(<Reserva />)

    for (const enlace of screen.getAllByRole('link')) {
      expect(enlace).not.toHaveAttribute('target')
    }
  })
})

describe('@s3 el href de WhatsApp DERIVA de F-02 y lleva el texto demo urlencoded, sin aseverar el host', () => {
  it('@s3 el href contiene el E.164 sin "+" y el texto urlencoded exacto; nunca el formato legible ni el número falso', () => {
    const horneado = renderToString(<Reserva />)
    const enlace = /<a[^>]*href="([^"]*)"[^>]*>WhatsApp<\/a>/.exec(horneado)

    expect(enlace).not.toBeNull()
    const href = enlace?.[1] ?? ''

    expect(href).toContain('34625223366')
    expect(href).toContain(
      '?text=Hola%2C%20quiero%20reservar%20por%20chat%20en%20Nails%20Lash%20Studio.',
    )
    expect(href).not.toMatch(/\s/)
    expect(href).not.toContain(',')
    expect(href).not.toContain('625 22 33 66')
    expect(href).not.toContain('600123456')
    // A-10: el host NO se asevera aquí (ni wa.me ni api.whatsapp.com); se verifica a mano.
  })
})

describe('@s4 el .tsx NO hornea ni el número, ni el host, ni el texto demo — guarda a nivel de FUENTE', () => {
  it('@s4 el .tsx importa TELEFONO/waHref/telHref (ancla positiva) y NO contiene los literales prohibidos', () => {
    const bytes = bytesTsx()

    expect(bytes).toContain('export function Reserva')
    expect(bytes).toContain('waHref(')
    expect(bytes).toContain('telHref(')
    expect(bytes).toContain("from '../lib/site'")
    expect(bytes).toContain('TELEFONO')

    expect(bytes).not.toContain('625 22 33 66')
    expect(bytes).not.toContain('34625223366')
    expect(bytes).not.toContain('+34625223366')
    expect(bytes).not.toContain('600123456')
    expect(bytes).not.toContain('wa.me')
    expect(bytes).not.toContain('api.whatsapp.com')
    expect(bytes).not.toContain('whatsapp.com')
    expect(bytes).not.toContain('Hola, quiero reservar por chat en Nails Lash Studio.')
  })
})

describe('@s5 el href de llamar DERIVA de telHref y normaliza a E.164', () => {
  it('@s5 el href es exactamente "tel:+34625223366" (ancla positiva: el h2 del diseño está presente)', () => {
    const horneado = renderToString(<Reserva />)
    const enlace = /<a[^>]*href="([^"]*)"[^>]*>Llamar al estudio<\/a>/.exec(horneado)

    expect(horneado).toContain(TITULO)
    expect(enlace).not.toBeNull()
    expect(enlace?.[1]).toBe('tel:+34625223366')
    expect(enlace?.[1]).not.toContain(' ')
    expect(enlace?.[1]).not.toContain('-')
    expect(enlace?.[1]).not.toBe('tel:+34600123456')
  })
})

describe('@s6 en la columna izquierda YA NO HAY mini-calendario', () => {
  it('@s6 tras hidratar: el h2 y los dos enlaces siguen (ancla), CERO aria-pressed y sin rótulos ni horas del calendario', () => {
    render(<Reserva />)

    expect(screen.getByText(TITULO)).toBeInTheDocument()
    expect(screen.getByRole('link', { name: ENLACE_WA })).toBeInTheDocument()
    expect(screen.getByRole('link', { name: ENLACE_TEL })).toBeInTheDocument()

    expect(document.querySelectorAll('[aria-pressed]')).toHaveLength(0)
    expect(screen.queryByText('Servicio')).toBeNull()
    expect(screen.queryByText('Día')).toBeNull()
    expect(screen.queryByText('Hora')).toBeNull()
    expect(screen.queryByText('Cargando días…')).toBeNull()

    for (const hora of ['10:00', '11:30', '13:00', '16:00', '17:30', '19:00']) {
      expect(screen.queryByRole('button', { name: hora })).toBeNull()
    }
    expect(screen.queryByText('Elige servicio, día y hora')).toBeNull()
    expect(screen.queryByRole('link', { name: 'Reservar por WhatsApp' })).toBeNull()
  })

  it('@s6 los bytes de Reserva.tsx no contienen "Cargando días", ni "DOW", ni "HORAS", ni "diaIdx", ni "horaIdx"', () => {
    const bytes = bytesTsx()

    expect(bytes).not.toContain('Cargando días')
    expect(bytes).not.toContain('DOW')
    expect(bytes).not.toContain('HORAS')
    expect(bytes).not.toContain('diaIdx')
    expect(bytes).not.toContain('horaIdx')
  })
})

describe('@s7 la hoja de estilos pierde los bloques que solo vestían al calendario y conserva los vivos', () => {
  function scss(): string {
    return readFileSync('src/components/reserva.module.scss', 'utf8')
  }

  it('@s7 [AJUSTADO F-23] declara los selectores vivos de la sección (ancla positiva)', () => {
    const hoja = scss()

    for (const selector of ['.reserva', '.rejilla', '.acciones']) {
      expect(hoja).toMatch(new RegExp(`\\${selector}\\b`))
    }
  })

  it('@s7 [AJUSTADO F-23] YA NO declara los selectores del chat: se mudaron a chat-nailbot.module.scss', () => {
    const hoja = scss()

    expect(hoja).toMatch(/\.acciones\b/)
    for (const selector of [
      '.chat',
      '.chatCabecera',
      '.avatar',
      '.chatNombre',
      '.enLinea',
      '.hilo',
      '.burbujaBot',
      '.burbujaUsuario',
      '.chatPie',
      '.opciones',
      '.chipChat',
      '.entrada',
      '.reiniciar',
    ]) {
      expect(hoja, selector).not.toMatch(new RegExp(`\\${selector}\\b`))
    }
  })

  it('@s7 NO declara ninguno de los selectores del mini-calendario retirado', () => {
    const hoja = scss()

    for (const selector of [
      '.paso',
      '.pasoTitulo',
      '.dia',
      '.diaActivo',
      '.diaDow',
      '.diaNum',
      '.cargando',
      '.chip',
      '.chipActivo',
      '.deshabilitado',
    ]) {
      expect(hoja).not.toMatch(new RegExp(`\\${selector}\\b`))
    }
  })

  it('@s7 no contiene "url(" ni "@font-face": no estrena ningún subrecurso', () => {
    const hoja = scss()

    expect(hoja).not.toContain('url(')
    expect(hoja).not.toContain('@font-face')
  })
})

// @s8 RETIRADO (ENMIENDA F-23, 2026-09-27): la cabecera «Nails Lash Studio» + «en línea» + avatar «nl»
// la sustituye nailbot_chat_compartido @s1 (chat-nailbot.test.tsx). Tag no reutilizado.

describe('@s9 el chat viaja HORNEADO: sin JS ya se ve el primer mensaje y sus tres opciones', () => {
  it('@s9 el hilo horneado tiene EXACTAMENTE una burbuja con el saludo y se hornean las tres opciones; sin input ni "Reservar otra cita"', () => {
    const horneado = renderToString(<Reserva />)
    const totalBurbujas =
      (horneado.match(/data-de="bot"/g) ?? []).length +
      (horneado.match(/data-de="usuario"/g) ?? []).length

    expect(totalBurbujas).toBe(1)
    // [AJUSTADO F-23] esa única burbuja es del BOT.
    expect(horneado).toMatch(/data-de="bot"[^>]*>¡Hola! Soy Nailbot 💅/)
    expect(horneado).toContain(SALUDO)
    expect(horneado).toContain('>Uñas<')
    expect(horneado).toContain('>Pestañas<')
    expect(horneado).toContain('>Cejas<')
    expect(horneado).not.toContain('placeholder="Escribe tu nombre…"')
    expect(horneado).not.toContain('Reservar otra cita')
  })
})

describe('@s10 las opciones del primer paso son las categorías REALES del salón', () => {
  it('@s10 son exactamente tres, en este orden: Uñas, Pestañas, Cejas', () => {
    render(<Reserva />)

    expect(screen.getAllByRole('button').map((boton) => boton.textContent)).toEqual([
      'Uñas',
      'Pestañas',
      'Cejas',
    ])
  })

  it('@s10 en el fragmento horneado no aparece "Facial" ni "Depilación", sin distinguir mayúsculas', () => {
    const horneado = renderToString(<Reserva />).toLowerCase()

    expect(horneado).not.toContain('facial')
    expect(horneado).not.toContain('depilaci')
  })
})

describe('@s11 elegir una opción añade mi respuesta y encadena la siguiente pregunta', () => {
  it('@s11 al pulsar "Uñas" el hilo pasa a tener EXACTAMENTE tres burbujas y cambian las opciones visibles', () => {
    const { container } = render(<Reserva />)

    fireEvent.click(screen.getByRole('button', { name: 'Uñas' }))

    expect(burbujasDe(container).map((b) => b.textContent)).toEqual([SALUDO, 'Uñas', PREGUNTA_DIA])
    expect(screen.getAllByRole('button').map((b) => b.textContent)).toEqual([
      'Entre semana',
      'Un sábado',
      'Lo antes posible',
    ])
  })
})

// @s12 RETIRADO (ENMIENDA F-23, 2026-09-27): el guion de Nailbot (preguntas y botones de cada paso) lo
// fija ÍNTEGRO nailbot_chat_compartido @s3 (chat-nailbot.test.tsx); el «no hay quinto paso», @s6.
// Tag no reutilizado.

describe('@s13 el cuarto paso pide el nombre por texto libre, sin botones de opción', () => {
  it('@s13 hay un campo con placeholder y nombre accesible correctos, y un botón "Enviar" cuyo nombre accesible NO es el glifo', () => {
    render(<Reserva />)
    avanzarHastaElNombre()

    const campo = screen.getByPlaceholderText('Escribe tu nombre…')
    expect(campo).toHaveAccessibleName('Tu nombre')

    const enviar = screen.getByRole('button', { name: 'Enviar' })
    expect(enviar.textContent).toBe('→')
    expect(screen.queryByRole('button', { name: '→' })).toBeNull()
  })

  it('@s13 [AJUSTADO F-23] los botones del paso son EXACTAMENTE «Enviar» y «Prefiero no decirlo»: ningún chip del guion', () => {
    render(<Reserva />)
    avanzarHastaElNombre()

    expect(
      screen.getAllByRole('button').map((b) => b.getAttribute('aria-label') ?? b.textContent),
    ).toEqual(['Enviar', 'Prefiero no decirlo'])
  })

  it('@s13 el campo NACE vacío: al aparecer por primera vez no trae nada preescrito', () => {
    render(<Reserva />)
    avanzarHastaElNombre()

    // Mutación (deuda 2026-07-23): el estado inicial del borrador es '' y NADIE lo reescribe antes
    // de que el campo aparezca — el mutante `useState("Stryker was here!")` hornearía ese texto en
    // el input la primera vez que se muestra. @s14 y @s17 no lo cazan porque siempre ESCRIBEN en el
    // campo (fireEvent.change) antes de mirar su valor.
    expect(screen.getByPlaceholderText('Escribe tu nombre…')).toHaveValue('')
  })
})

describe('@s14 enviar el nombre vacío o solo espacios no añade NADA al hilo', () => {
  const casos: readonly [string, string][] = [
    ['', 'la cadena vacía'],
    ['   ', 'solo espacios'],
  ]

  for (const [escrito, descripcion] of casos) {
    it(`@s14 con el campo en ${descripcion}, el hilo sigue en 7 burbujas y el paso 4 sigue activo`, () => {
      const { container } = render(<Reserva />)
      avanzarHastaElNombre()

      fireEvent.change(screen.getByPlaceholderText('Escribe tu nombre…'), {
        target: { value: escrito },
      })
      fireEvent.click(screen.getByRole('button', { name: 'Enviar' }))

      expect(burbujasDe(container)).toHaveLength(7)
      expect(screen.queryByText('undefined')).toBeNull()
      expect(screen.getByPlaceholderText('Escribe tu nombre…')).toBeInTheDocument()
    })
  }
})

describe('@s15 completar el guion muestra el resumen interpolado y cierra el chat', () => {
  it('@s15 con Uñas · Entre semana · Por la mañana · "Marta", la última burbuja es el resumen EXACTO y el chat se cierra', () => {
    const { container } = render(<Reserva />)
    avanzarHastaElNombre()

    fireEvent.change(screen.getByPlaceholderText('Escribe tu nombre…'), {
      target: { value: 'Marta' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Enviar' }))

    expect(screen.getByText(RESUMEN_MARTA)).toBeInTheDocument()
    expect(screen.queryByPlaceholderText('Escribe tu nombre…')).toBeNull()
    // Solo el botón "Reservar otra cita" sigue en pie: ni chips ni input.
    expect(screen.getAllByRole('button')).toHaveLength(1)
    expect(screen.getByRole('button', { name: 'Reservar otra cita' })).toBeInTheDocument()

    // Mutación (cierre de deuda D6): el resumen lo dice el BOT, no la usuaria — mata el mutante que
    // invierte `deBot` en la burbuja final (Reserva.tsx), que de otro modo produce el mismo DOM salvo
    // por este atributo, y ningún test previo lo comprobaba.
    const burbujas = burbujasDe(container)
    expect(burbujas[burbujas.length - 1]).toHaveAttribute('data-de', 'bot')
  })
})

describe('@s16 la tecla Enter equivale al botón de enviar; cualquier otra tecla no envía nada', () => {
  it('@s16 Enter con "Marta" escrito hace ganar la burbuja "Marta" y el resumen final', () => {
    render(<Reserva />)
    avanzarHastaElNombre()

    const campo = screen.getByPlaceholderText('Escribe tu nombre…')
    fireEvent.change(campo, { target: { value: 'Marta' } })
    fireEvent.keyDown(campo, { key: 'Enter' })

    expect(screen.getByText('Marta')).toBeInTheDocument()
    expect(screen.getByText(RESUMEN_MARTA)).toBeInTheDocument()
  })

  it('@s16 Escape NO cambia nada: sigue con las mismas burbujas y el campo sigue con "Marta"', () => {
    const { container } = render(<Reserva />)
    avanzarHastaElNombre()

    const campo = screen.getByPlaceholderText('Escribe tu nombre…')
    fireEvent.change(campo, { target: { value: 'Marta' } })
    fireEvent.keyDown(campo, { key: 'Escape' })

    expect(burbujasDe(container)).toHaveLength(7)
    expect(screen.getByPlaceholderText('Escribe tu nombre…')).toHaveValue('Marta')
  })
})

describe('@s17 "Reservar otra cita" reinicia el guion sin rastro de las respuestas previas', () => {
  it('@s17 el hilo vuelve a tener EXACTAMENTE una burbuja (el saludo) y las tres opciones iniciales', () => {
    const { container } = render(<Reserva />)
    avanzarHastaElNombre()
    fireEvent.change(screen.getByPlaceholderText('Escribe tu nombre…'), {
      target: { value: 'Marta' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Enviar' }))

    fireEvent.click(screen.getByRole('button', { name: 'Reservar otra cita' }))

    expect(burbujasDe(container).map((b) => b.textContent)).toEqual([SALUDO])
    expect(screen.getAllByRole('button').map((b) => b.textContent)).toEqual([
      'Uñas',
      'Pestañas',
      'Cejas',
    ])
    expect(screen.queryByRole('button', { name: 'Reservar otra cita' })).toBeNull()
    expect(screen.queryByPlaceholderText('Escribe tu nombre…')).toBeNull()
  })

  it('@s17 el "rastro" también cubre el campo de nombre: al volver a llegar al cuarto paso, está VACÍO, no con "Marta"', () => {
    render(<Reserva />)
    avanzarHastaElNombre()
    fireEvent.change(screen.getByPlaceholderText('Escribe tu nombre…'), {
      target: { value: 'Marta' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Enviar' }))
    fireEvent.click(screen.getByRole('button', { name: 'Reservar otra cita' }))

    avanzarHastaElNombre()

    // Mutación (cierre de deuda D6): el reinicio limpia LOS CINCO estados, incluido el borrador del
    // nombre. Sin este test, quitar ese `setBorrador('')` de `reiniciar` deja el test verde y una
    // segunda visitante vería el nombre "Marta" ya escrito en el campo.
    expect(screen.getByPlaceholderText('Escribe tu nombre…')).toHaveValue('')
  })
})

describe('@s18 el hilo se desplaza automáticamente hasta el último mensaje', () => {
  it('@s18 con scrollHeight fijado a mano en 500, añadir un mensaje deja el scrollTop del hilo en 500', () => {
    render(<Reserva />)
    // 🔴 jsdom no calcula layout: sin fijar scrollHeight a mano, comparar 0 con 0 pasaría por vacuidad.
    const hilo = screen.getByText(SALUDO).parentElement as HTMLElement
    Object.defineProperty(hilo, 'scrollHeight', { value: 500, configurable: true })
    hilo.scrollTop = 0

    fireEvent.click(screen.getByRole('button', { name: 'Uñas' }))

    expect(hilo.scrollTop).toBe(500)
  })
})

describe('@s18 desplazarAlFinal, la lógica PURA del autoscroll, se ejercita por VALOR', () => {
  // La guarda del ref sin montar vivía INOBSERVABLE dentro del componente: el hilo se renderiza
  // SIEMPRE, así que `hilo.current` nunca era null en el efecto y el mutante `if (true)` producía
  // el mismo comportamiento (deuda de mutación 2026-07-23). Extraída aquí (patrón claveBurbuja /
  // equipo-logica), el null es una ENTRADA real del test y los mutantes de la guarda mueren por valor.
  it('@s18 con un nodo, deja scrollTop EXACTAMENTE en su scrollHeight (500)', () => {
    const nodo = { scrollTop: 0, scrollHeight: 500 }

    desplazarAlFinal(nodo)

    expect(nodo.scrollTop).toBe(500)
  })

  it('@s18 con null (el ref aún sin montar) no hace nada y NO lanza', () => {
    expect(() => desplazarAlFinal(null)).not.toThrow()
  })
})

describe('@s19 quién habla en cada burbuja vive en un atributo CONSULTABLE, no en una clase CSS', () => {
  it('@s19 la burbuja del saludo expone data-de="bot" y la de mi respuesta expone data-de="usuario"', () => {
    const { container } = render(<Reserva />)
    fireEvent.click(screen.getByRole('button', { name: 'Uñas' }))

    const burbujas = burbujasDe(container)
    expect(burbujas).toHaveLength(3)
    expect(burbujas[0]).toHaveAttribute('data-de', 'bot')
    expect(burbujas[1]).toHaveAttribute('data-de', 'usuario')
    expect(burbujas[2]).toHaveAttribute('data-de', 'bot')
  })

  it('@s19 la función pura claveBurbuja decide la clase por VALOR: true → burbujaBot, false → burbujaUsuario', () => {
    expect(claveBurbuja(true)).toBe('burbujaBot')
    expect(claveBurbuja(false)).toBe('burbujaUsuario')
  })
})

describe('@s20 el nombre se interpola VERBATIM y ninguna burbuja emite "undefined"', () => {
  it('@s20 [AJUSTADO F-23] con Cejas · Lo antes posible · Me es indiferente · "Mª Ángeles & Co.", el resumen contiene los fragmentos exactos', () => {
    const { container } = render(<Reserva />)

    fireEvent.click(screen.getByRole('button', { name: 'Cejas' }))
    fireEvent.click(screen.getByRole('button', { name: 'Lo antes posible' }))
    fireEvent.click(screen.getByRole('button', { name: 'Me es indiferente' }))
    fireEvent.change(screen.getByPlaceholderText('Escribe tu nombre…'), {
      target: { value: 'Mª Ángeles & Co.' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Enviar' }))

    const burbujas = burbujasDe(container)
    const ultima = burbujas[burbujas.length - 1].textContent ?? ''

    expect(ultima).toContain('¡Gracias, Mª Ángeles & Co.! ✨')
    expect(ultima).toContain('Tu solicitud: Cejas · Lo antes posible · Me es indiferente.')
    // El texto VISIBLE (textContent) muestra el «&» tal cual; «&amp;» es solo la representación en
    // el HTML fuente (React escapa al insertar), nunca el texto que lee la usuaria.
    expect(ultima).not.toContain('&amp;')
    for (const burbuja of burbujas) {
      expect(burbuja.textContent).not.toContain('undefined')
    }
  })
})

describe('@s22 la sección NO compone la solicitud ni envía nada — eso sigue siendo F-13', () => {
  it('@s22 el href de WhatsApp lleva un mensaje FIJO: sin servicio, sin fecha, sin hora ni nombre de persona', () => {
    const horneado = renderToString(<Reserva />)
    const enlace = /<a[^>]*href="([^"]*)"[^>]*>WhatsApp<\/a>/.exec(horneado)
    const href = enlace?.[1] ?? ''

    expect(href).toContain('?text=')
    expect(href).not.toMatch(/U%C3%B1as|Pesta%C3%B1as|Cejas/)
    expect(href).not.toMatch(/%3A\d{2}/)
    expect(href).not.toContain('Marta')
  })

  it('@s22 los bytes de Reserva.tsx no contienen "fetch(", ni "XMLHttpRequest", ni "window.location", ni "form action"', () => {
    const bytes = bytesTsx()

    expect(bytes).not.toContain('fetch(')
    expect(bytes).not.toContain('XMLHttpRequest')
    expect(bytes).not.toContain('window.location')
    expect(bytes).not.toContain('form action')
  })

  it('@s22 completar el chat no hace ninguna petición de red: el resumen es una burbuja LOCAL', () => {
    const fetchEspiado = vi.fn()
    vi.stubGlobal('fetch', fetchEspiado)

    render(<Reserva />)
    avanzarHastaElNombre()
    fireEvent.change(screen.getByPlaceholderText('Escribe tu nombre…'), {
      target: { value: 'Marta' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Enviar' }))

    expect(fetchEspiado).not.toHaveBeenCalled()
  })
})

describe('@s23 mensajeReserva compone, en castellano natural, los cuatro datos de la clienta', () => {
  it('@s23 con Uñas · Entre semana · Por la mañana · "Marta" devuelve el texto EXACTO', () => {
    expect(
      mensajeReserva({
        servicio: 'Uñas',
        dia: 'Entre semana',
        franja: 'Por la mañana',
        nombre: 'Marta',
      }),
    ).toBe(
      'Hola, quiero reservar: Uñas · Entre semana · Por la mañana. Me llamo Marta y os escribo desde la web. ¿Podéis confirmarme la hora exacta?',
    )
  })

  it('@s23 con otros cuatro valores (acentos, superíndice y "&") devuelve el texto EXACTO: mata al mutante que fija un valor o pierde un campo', () => {
    expect(
      mensajeReserva({
        servicio: 'Cejas',
        dia: 'Este fin de semana',
        franja: 'Me es indiferente',
        nombre: 'Mª Ángeles & Co.',
      }),
    ).toBe(
      'Hola, quiero reservar: Cejas · Este fin de semana · Me es indiferente. Me llamo Mª Ángeles & Co. y os escribo desde la web. ¿Podéis confirmarme la hora exacta?',
    )
  })

  it('@s23 [AJUSTADO F-23] SIN nombre (campo ausente) no menciona ningún nombre: jamás «Me llamo undefined»', () => {
    expect(
      mensajeReserva({ servicio: 'Cejas', dia: 'Lo antes posible', franja: 'Por la tarde' }),
    ).toBe(
      'Hola, quiero reservar: Cejas · Lo antes posible · Por la tarde. Os escribo desde la web. ¿Podéis confirmarme la hora exacta?',
    )
  })
})

describe('@s24 al terminar el chat aparece, ANTES de "Reservar otra cita", un enlace con la reserva ya escrita', () => {
  it('@s24 el enlace final reutiliza las clases GLOBALES demo-btn demo-btn--wa (MINIMO_DE_PARES no gana filas)', () => {
    render(<Reserva />)
    fireEvent.click(screen.getByRole('button', { name: 'Uñas' }))
    fireEvent.click(screen.getByRole('button', { name: 'Entre semana' }))
    fireEvent.click(screen.getByRole('button', { name: 'Por la mañana' }))
    fireEvent.click(screen.getByRole('button', { name: 'Prefiero no decirlo' }))

    const enlace = screen.getByRole('link', { name: 'Enviar la reserva por WhatsApp' })
    // Clases globales (observables con css:false), por el atributo `class`: jamás toHaveClass.
    expect(enlace.getAttribute('class')?.split(/\s+/)).toEqual(['demo-btn', 'demo-btn--wa'])
  })

  it('@s24 no existe antes de terminar; al terminar, va ANTES de "Reservar otra cita" con nombre accesible, href y mensaje correctos', () => {
    const { container } = render(<Reserva />)
    // ANTES de terminar (recién montado): el enlace NO existe.
    expect(screen.queryByText('Enviar la reserva por WhatsApp')).toBeNull()

    fireEvent.click(screen.getByRole('button', { name: 'Uñas' }))
    // A MITAD del guion: sigue sin existir.
    expect(screen.queryByText('Enviar la reserva por WhatsApp')).toBeNull()

    fireEvent.click(screen.getByRole('button', { name: 'Entre semana' }))
    fireEvent.click(screen.getByRole('button', { name: 'Por la mañana' }))
    fireEvent.change(screen.getByPlaceholderText('Escribe tu nombre…'), {
      target: { value: 'Marta' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Enviar' }))

    // Solo "Reservar otra cita" sigue siendo un <button>; el nuevo CTA es un <a>.
    expect(screen.getAllByRole('button').map((b) => b.textContent)).toEqual(['Reservar otra cita'])

    const enlaceWa = screen.getByRole('link', { name: 'Enviar la reserva por WhatsApp' })
    expect(enlaceWa).not.toHaveAttribute('target')

    // "ANTES" en el DOM: su posición en el HTML precede a la del botón de reinicio.
    const html = container.innerHTML
    expect(html.indexOf('Enviar la reserva por WhatsApp')).toBeLessThan(
      html.indexOf('Reservar otra cita'),
    )

    const href = enlaceWa.getAttribute('href') ?? ''
    expect(href).toContain('34625223366')
    const texto = decodeURIComponent(href.split('?text=')[1] ?? '')
    // Decodificado con el inverso NATIVO (ningún código de producción llama a decodeURIComponent):
    // evita transcribir a mano el urlencoded largo sin reintroducir la tautología de reejecutar
    // mensajeReserva/waHref contra su propio resultado.
    expect(texto).toBe(
      'Hola, quiero reservar: Uñas · Entre semana · Por la mañana. Me llamo Marta y os escribo desde la web. ¿Podéis confirmarme la hora exacta?',
    )
  })
})
