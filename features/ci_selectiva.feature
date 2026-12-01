# language: es
Característica: Validación selectiva del sitio del salón

  Escenario: PR que modifica la prueba unitaria del horario
    Dado que solo cambia src/lib/horario.test.ts
    Cuando se verifica la propuesta
    Entonces se ejecutan los controles rápidos, la prueba de humo y la del horario

  Escenario: Integración, nocturna o cambios sensibles
    Cuando la selección indica la batería completa
    Entonces se comprueban sitio, ejemplos, mutación y dependencias
    Y el reportero reconcilia los fallos o recuperaciones de la rama principal

  Escenario: Fallo y recuperación de la imagen de la API o de la publicación en Pages
    Dado un push a main que ejecuta uno de los dos workflows de publicación
    Cuando el workflow termina con fallo y una ejecución posterior tiene éxito
    Entonces el observador abre y cierra la incidencia del workflow correspondiente
