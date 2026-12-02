// Served to the engine after a script inserted `<script src>` (WHATWG HTML §4.12.1).
document.getElementById('external').textContent = 'external';
document.getElementById('current').textContent = String(document.currentScript && document.currentScript.tagName);
var chained = document.createElement('script');
chained.text = "document.getElementById('chained').textContent = 'chained';";
document.body.appendChild(chained);
