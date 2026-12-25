(() => {
  // CDP omits file-backed upload bytes. Retain only immutable Blob objects,
  // never file paths, and read one bounded slice per request from the daemon.
  if (window.__browserLiteUploads) return;
  const pending = new Map(), active = new Map();
  function remember(url, method, body) {
    if (!(body instanceof Blob) || !body.size) return;
    const key = String(method).toUpperCase() + ' ' + new URL(url, document.baseURI).href.split('#')[0];
    const list = pending.get(key) || [];
    if (list.length >= 16) return;
    list.push(body);
    pending.set(key,list);
    setTimeout(() => {
      const index = list.indexOf(body);
      if (index >= 0) list.splice(index,1);
      if (!list.length && pending.get(key) === list) pending.delete(key);
    },60000);
  }
  const fetch = window.fetch;
  window.fetch = function(input, init) {
    const result = fetch.apply(this,arguments);
    try { remember(input instanceof Request ? input.url : input, init?.method || input?.method || 'GET', init?.body); } catch {}
    return result;
  };
  const xhr = XMLHttpRequest.prototype, open = xhr.open, send = xhr.send;
  const requests = new WeakMap();
  xhr.open = function(method,url) {
    const result = open.apply(this,arguments);
    requests.set(this,{method,url});
    return result;
  };
  xhr.send = function(body) {
    const result = send.apply(this,arguments);
    const req = requests.get(this);
    if (req) try { remember(req.url,req.method,body); } catch {}
    return result;
  };
  Object.defineProperty(window,'__browserLiteUploads',{value:async (key,id,pos) => {
    if (pos === 0) {
      const list = pending.get(key);
      if (!list || list.length !== 1) return null;
      active.set(id,list.shift());
      setTimeout(()=>active.delete(id),120000);
    }
    const blob=active.get(id);
    if (!blob) return null;
    const reader=new FileReader();
    const data = await new Promise((resolve,reject)=>{
      reader.onload=()=>resolve(reader.result.split(',')[1]);
      reader.onerror=()=>reject(reader.error);
      reader.readAsDataURL(blob.slice(pos,pos+262144));
    });
    if(pos+262144>=blob.size) active.delete(id);
    return {size:blob.size,data};
  }});
})();
