const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('meetingDesktop', {
  updateStatus: () => ipcRenderer.invoke('meeting:update-status'),
  updateCommand: (action, value) => ipcRenderer.invoke('meeting:update-command', action, value),
  quit: () => ipcRenderer.send('meeting:quit'),
});
