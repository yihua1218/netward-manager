import Desktop from './Desktop';
import React from 'react';
import ReactDOM from 'react-dom/client';
import App from './App';
import { AuthProvider } from './AuthContext';
import './i18n';
import './index.css';

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    {window.netward ? <Desktop /> : <AuthProvider>
      <App />
    </AuthProvider>}
  </React.StrictMode>,
);
