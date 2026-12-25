(() => {
    const hints = navigator.userAgentData;
    const brand = hints?.brands.find(b => /Chrome|Edge|Opera|Brave|Vivaldi/i.test(b.brand))
        ?? hints?.brands.find(b => b.brand === "Chromium");
    return {
        system: hints?.platform || navigator.platform,
        brand: brand?.brand,
        cores: navigator.hardwareConcurrency,
        viewport: outerWidth + " × " + outerHeight,
        scale: devicePixelRatio
    };
})()
