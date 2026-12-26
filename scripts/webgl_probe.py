"""Shared one-pixel WebGL check for the staged browser."""

PIXEL_TEST = """(() => {
    const c=document.createElement('canvas');
    c.width=c.height=1;
    const gl=c.getContext('webgl');
    if (!gl) return null;
    const pixel=new Uint8Array(4);
    gl.clearColor(1,0,0,1);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.readPixels(0,0,1,1,gl.RGBA,gl.UNSIGNED_BYTE,pixel);
    const error=gl.getError();
    gl.getExtension('WEBGL_lose_context')?.loseContext();
    return {pixel:Array.from(pixel),error};
})()"""


def verify_pixel(result):
    assert result and result["error"]==0,result
    assert all(abs(a-b)<=2 for a,b in zip(result["pixel"], [255, 0, 0, 255], strict=True)),result
