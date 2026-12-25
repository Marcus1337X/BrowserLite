(async () => {
    const n = navigator, hints = n.userAgentData;
    let ua = {};
    try {
        ua = await hints.getHighEntropyValues(["architecture","bitness","platformVersion","fullVersionList","model","wow64"]);
    } catch {}
    const brands = (ua.fullVersionList || hints?.brands || []).map(b=>b.brand+" "+b.version).join(" / ");
    let vendor, renderer, webgl;
    try {
        const canvas = document.createElement("canvas");
        const gl = canvas.getContext("webgl2") || canvas.getContext("webgl");
        if (gl) {
            const ext = gl.getExtension("WEBGL_debug_renderer_info");
            vendor = gl.getParameter(ext?.UNMASKED_VENDOR_WEBGL ?? gl.VENDOR);
            renderer = gl.getParameter(ext?.UNMASKED_RENDERER_WEBGL ?? gl.RENDERER);
            webgl = gl.getParameter(gl.VERSION);
            gl.getExtension("WEBGL_lose_context")?.loseContext();
        }
    } catch {}
    return {
        vendor, renderer, webgl, orientation:screen.orientation?.type,
        pixelDepth:screen.pixelDepth, pdf:n.pdfViewerEnabled, wow64:ua.wow64,
        colorScheme:matchMedia("(prefers-color-scheme: dark)").matches ? "深色" : "浅色",
        userAgent:n.userAgent, brand:brands, system:hints?.platform, platformVersion:ua.platformVersion,
        platform:n.platform, architecture:ua.architecture, bits:ua.bitness, model:ua.model,
        cores:n.hardwareConcurrency, memory:n.deviceMemory, touch:n.maxTouchPoints,
        mobile:hints ? (hints.mobile ? "是" : "否") : undefined,
        language:n.language, languages:n.languages.join(", "), timezone:Intl.DateTimeFormat().resolvedOptions().timeZone,
        screen:screen.width+" × "+screen.height, available:screen.availWidth+" × "+screen.availHeight,
        viewport:innerWidth+" × "+innerHeight, scale:devicePixelRatio, color:screen.colorDepth,
        cookies:n.cookieEnabled ? "允许" : "禁用",
        rtc:typeof RTCPeerConnection==="function" ? "可用" : "不可用",
        dnt:n.doNotTrack ?? "未设置"
    };
})()
