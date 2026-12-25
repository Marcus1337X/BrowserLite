(async () => {
  const canvas = document.createElement('canvas')
  const ctx = canvas.getContext('2d')
  ctx.font = '18px Arial'
  ctx.fillText('BrowserLite 你好', 4, 20)
  let gpu
  if (allowWebGL) {
    try {
      const gl = document.createElement('canvas').getContext('webgl')
      const info = gl?.getExtension('WEBGL_debug_renderer_info')
      if (info) gpu = gl.getParameter(info.UNMASKED_RENDERER_WEBGL) || undefined
      gl?.getExtension('WEBGL_lose_context')?.loseContext()
    } catch {}
  }
  const span = document.createElement('span')
  span.style.cssText = 'position:fixed;visibility:hidden;left:1.25px'
  span.textContent = 'BrowserLite'
  document.documentElement.appendChild(span)
  const rect = span.getClientRects()[0]?.toJSON()
  span.remove()
  const audio = new OfflineAudioContext(1, 512, 44100)
  const osc = audio.createOscillator()
  osc.connect(audio.destination)
  osc.start()
  const wave = await audio.startRendering()
  return {userAgent:navigator.userAgent,platform:navigator.platform,cores:navigator.hardwareConcurrency,
    languages:navigator.languages, timezone:Intl.DateTimeFormat().resolvedOptions().timeZone,
    viewport:[innerWidth,innerHeight,devicePixelRatio],canvas:canvas.toDataURL(),
    fonts:['Arial','Consolas','Microsoft YaHei','Segoe UI'].filter(f=>document.fonts.check('16px "' + f + '"')),
    audio:Array.from(wave.getChannelData(0).slice(0,16)),clientRects:rect,
    gpu,webRTC:typeof RTCPeerConnection === 'function' ? 'function' : undefined}
})()
