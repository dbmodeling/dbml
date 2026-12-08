(function(){
  var root = document.documentElement;
  var themeBtn = document.getElementById('theme-toggle');
  if (themeBtn) {
    themeBtn.addEventListener('click', function() {
      var next = root.getAttribute('data-theme') === 'dark' ? 'light' : 'dark';
      root.setAttribute('data-theme', next);
      themeBtn.textContent = next === 'dark' ? 'Light' : 'Dark';
    });
  }
  var search = document.getElementById('doc-search');
  if (search) {
    search.addEventListener('input', function() {
      var q = search.value.trim().toLowerCase();
      document.querySelectorAll('[data-search]').forEach(function(el) {
        var hay = el.getAttribute('data-search') || '';
        el.classList.toggle('hidden', q !== '' && hay.indexOf(q) === -1);
      });
    });
  }
  var stage = document.getElementById('diagram-stage');
  var inner = document.getElementById('diagram-inner');
  var toggleBtn = document.getElementById('toggle-diagram');
  if (toggleBtn && stage) {
    toggleBtn.addEventListener('click', function() {
      var c = stage.classList.toggle('collapsed');
      toggleBtn.textContent = c ? 'Show' : 'Hide';
    });
  }
  if (stage && inner) {
    var scale = 1, tx = 16, ty = 16, drag = false, sx = 0, sy = 0;
    var apply = function() { inner.style.transform = 'translate(' + tx + 'px,' + ty + 'px) scale(' + scale + ')'; };
    apply();
    document.querySelectorAll('[data-zoom]').forEach(function(btn) {
      btn.addEventListener('click', function() {
        var d = Number(btn.getAttribute('data-zoom'));
        if (d === 0) { scale = 1; tx = 16; ty = 16; }
        else { scale = Math.min(3, Math.max(0.2, scale * (d > 0 ? 1.2 : 1 / 1.2))); }
        apply();
      });
    });
    stage.addEventListener('wheel', function(e) {
      e.preventDefault();
      var factor = e.deltaY < 0 ? 1.12 : 1 / 1.12;
      scale = Math.min(3, Math.max(0.2, scale * factor));
      apply();
    }, { passive: false });
    stage.addEventListener('mousedown', function(e) { drag = true; sx = e.clientX - tx; sy = e.clientY - ty; stage.classList.add('dragging'); });
    window.addEventListener('mousemove', function(e) { if (!drag) return; tx = e.clientX - sx; ty = e.clientY - sy; apply(); });
    window.addEventListener('mouseup', function() { drag = false; stage.classList.remove('dragging'); });
  }
})();
