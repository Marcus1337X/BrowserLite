(async () => {
    const n = navigator, hints = n.userAgentData;
    let ua = {};
    try {
        ua = await hints.getHighEntropyValues(["architecture","bitness","platformVersion","fullVersionList","model"]);
    } catch {}
    const brands = (ua.fullVersionList || hints?.brands || []).map(b=>b.brand+" "+b.version).join(" / ");
    return {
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
