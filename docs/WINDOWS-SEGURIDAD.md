# Windows bloquea R2D2 — diagnóstico y solución

Esta guía sirve cuando Windows muestra **SmartScreen**, **Control inteligente de
aplicaciones (Smart App Control)** o indica que R2D2 podría no ser seguro.

> Importante: Smart App Control no permite crear una excepción solo para R2D2.
> Desactivarlo reduce la protección de **todo Windows**, no únicamente de esta
> aplicación. No cambies directamente el registro de Windows.

## 1. Verificar que el archivo no fue alterado

Abre PowerShell y calcula el SHA-256:

```powershell
Get-FileHash "C:\r2d2-compactor\r2d2-compactor.exe" -Algorithm SHA256
```

Para un build de prueba:

```powershell
Get-FileHash "C:\r2d2-compactor\r2d2-test.exe" -Algorithm SHA256
```

Compara el valor con `checksums.txt` de la versión publicada o con el checksum
entregado por el desarrollador. Si no coincide, no ejecutes el archivo.

## 2. Comprobar si Windows marcó el archivo como descargado

```powershell
Get-Item "C:\r2d2-compactor\r2d2-compactor.exe" -Stream *
```

Si aparece `Zone.Identifier`, y el hash ya fue verificado, se puede retirar esa
marca **solo de ese archivo**:

```powershell
Unblock-File -LiteralPath "C:\r2d2-compactor\r2d2-compactor.exe"
```

Para el build de prueba:

```powershell
Unblock-File -LiteralPath "C:\r2d2-compactor\r2d2-test.exe"
```

`Unblock-File` elimina la marca `Zone.Identifier`; no desactiva el antivirus ni
Smart App Control. Microsoft recomienda verificar primero el archivo y su origen.

## 3. Consultar el estado de Smart App Control

Este comando es de solo lectura:

```powershell
Get-ItemPropertyValue `
  -Path "HKLM:\SYSTEM\CurrentControlSet\Control\CI\Policy" `
  -Name VerifiedAndReputablePolicyState
```

Resultados:

- `0`: desactivado.
- `1`: activo y aplicando bloqueos.
- `2`: modo evaluación.

Si devuelve `1` y R2D2 continúa bloqueado, quitar `Zone.Identifier` probablemente
no será suficiente: Smart App Control también evalúa la reputación y firma del
ejecutable.

## 4. Si Smart App Control bloquea R2D2

No existe un comando oficial para autorizar únicamente R2D2. Las alternativas
seguras son:

1. Mantener Smart App Control activo y no ejecutar ese build.
2. Probarlo dentro de Windows Sandbox.
3. Usar una versión de R2D2 firmada digitalmente.
4. Como decisión consciente del propietario del equipo, desactivar Smart App
   Control desde **Seguridad de Windows → Control de aplicaciones y navegador →
   Configuración de Control inteligente de aplicaciones**.

La cuarta opción afecta a todas las aplicaciones. Según la versión y estado de
Windows, volver a activar Smart App Control puede requerir restablecer o reinstalar
Windows. Lee la advertencia que muestra Windows antes de confirmar.

## Referencias oficiales

- [Control de aplicaciones y navegador — Microsoft Support](https://support.microsoft.com/en-us/windows/security/windows-security/app-browser-control-in-the-windows-security-app)
- [Preguntas frecuentes de Smart App Control](https://support.microsoft.com/windows/smart-app-control-frequently-asked-questions)
- [`Unblock-File` — Microsoft Learn](https://learn.microsoft.com/powershell/module/microsoft.powershell.utility/unblock-file)

