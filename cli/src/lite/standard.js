(async () => {
    const n = navigator, hints = n.userAgentData;
    let ua = {};
    try {
        ua = await hints.getHighEntropyValues(["architecture","bitness","platformVersion","fullVersionList","model","wow64"]);
    } catch {}
    const brands = ua.fullVersionList || hints?.brands || [];
    const primary = brands.find(b => /Chrome|Edge|Opera|Brave|Vivaldi/i.test(b.brand))
        ?? brands.find(b => b.brand === "Chromium");
    const short = (s, len = 44) => s?.length > len ? s.slice(0, len - 1).trim()+"…" : s;
    const major = s => s?.split(".")[0];
    const agent = n.userAgent.match(/(?:Edg|OPR|Firefox)\/\d+/)?.[0] ?? n.userAgent.match(/(?:Chrome|Safari)\/\d+/)?.[0];
    const os = hints?.platform || n.platform;
    const device = hints?.mobile === true ? "移动设备" : hints?.mobile === false ? "桌面设备" : "";
    const languages = n.languages || [];
    const orientation = screen.orientation?.type;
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
    const gpu = renderer?.replace(/^ANGLE \([^,]+,\s*/, "")
        .split(/,|\s+(?:Direct3D|D3D|OpenGL|Vulkan|Metal|\(0x)/i)[0].trim();
    const vendorName = vendor?.match(/NVIDIA|Intel|AMD|Apple|Qualcomm|ARM|Microsoft/i)?.[0] || vendor;
    return {
        vendor:short(vendorName), renderer:short(gpu),
        webgl:webgl?.split(" (")[0],
        orientation:orientation && (orientation.startsWith("landscape") ? "横屏" : "竖屏"),
        pixelDepth:screen.pixelDepth, pdf:n.pdfViewerEnabled, wow64:ua.wow64,
        colorScheme:matchMedia("(prefers-color-scheme: dark)").matches ? "深色" : "浅色",
        userAgent:agent ? [agent.replace("/", " "),os].filter(Boolean).join(" · ") : short(n.userAgent),
        brand:primary?.brand, brandVersion:major(primary?.version), system:os,
        platformVersion:major(ua.platformVersion),
        platform:n.platform, architecture:ua.architecture, bits:ua.bitness, model:short(ua.model),
        cores:n.hardwareConcurrency, memory:n.deviceMemory, touch:n.maxTouchPoints,
        mobile:device,
        language:n.language, languages:languages.length > 1 ? languages[0]+" 等 "+languages.length+" 种" : languages[0], timezone:Intl.DateTimeFormat().resolvedOptions().timeZone,
        screen:screen.width+" × "+screen.height, available:screen.availWidth+" × "+screen.availHeight,
        window:outerWidth+" × "+outerHeight, viewport:innerWidth+" × "+innerHeight, scale:devicePixelRatio, color:screen.colorDepth,
        cookies:n.cookieEnabled ? "允许" : "禁用",
        rtc:typeof RTCPeerConnection==="function" ? "可用" : "不可用",
        dnt:n.doNotTrack ?? "未设置"
    };
})()
