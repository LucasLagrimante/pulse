- **2026-11-28 · QA headless tem ponto cego em três módulos.** Com o `browser-fixture.js` atual,
  Serviços, Segurança e Desinstalar caem no error boundary (`Cannot read properties of undefined
  (reading 'length')` em `ServicesHub.tsx`): faltam mocks de IPC. Os screenshots desses módulos
  mostram a tela de recuperação, não a UI — não use-os como prova visual sem completar o fixture.
