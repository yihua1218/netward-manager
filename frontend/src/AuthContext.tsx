import React, { createContext, useContext, useEffect, useRef, useState } from 'react';
import axios from 'axios';

export type UserRole = 'admin' | 'user';

export interface User {
  id: string;
  email: string;
  role: UserRole;
  display_name: string | null;
  preferred_language: string;
}

interface AuthContextType {
  user: User | null;
  status: AuthState['status'];
  requestMagicLink: (email: string) => Promise<any>;
  verifyToken: (token: string) => Promise<void>;
  refreshUser: () => Promise<void>;
  logout: () => Promise<void>;
  authParams: () => Record<string, string>;
}

type AuthState =
  | { status: 'checking' | 'guest' | 'error'; user: null }
  | { status: 'authenticated'; user: User };

function isUser(value: unknown): value is User {
  if (!value || typeof value !== 'object') return false;
  const user = value as Partial<User>;
  return typeof user.id === 'string' && Boolean(user.id)
    && typeof user.email === 'string' && Boolean(user.email)
    && (user.role === 'admin' || user.role === 'user')
    && (user.display_name === null || typeof user.display_name === 'string')
    && typeof user.preferred_language === 'string';
}

const AuthContext = createContext<AuthContextType>({} as AuthContextType);

export const AuthProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [auth, setAuth] = useState<AuthState>({ status: 'checking', user: null });
  const epoch = useRef(0);

  const refreshUser = async () => {
    const request = ++epoch.current;
    setAuth({ status: 'checking', user: null });
    try {
      const { data } = await axios.get<unknown>('/api/me', { timeout: 15000 });
      if (request !== epoch.current) return;
      if (data === null) setAuth({ status: 'guest', user: null });
      else if (isUser(data)) setAuth({ status: 'authenticated', user: data });
      else setAuth({ status: 'error', user: null });
    } catch {
      if (request === epoch.current) setAuth({ status: 'error', user: null });
    }
  };

  useEffect(() => {
    try {
      localStorage.removeItem('netward_user_email');
    } catch {
      // Session checks use the server cookie even if storage is unavailable.
    }
    // The child login route can begin verification before this mount effect.
    // Do not let a concurrently issued /api/me supersede that verification.
    if (epoch.current === 0) void refreshUser();
  }, []);

  const requestMagicLink = async (email: string) => {
    const res = await axios.post('/api/auth/magic-link', { email });
    return res.data;
  };

  const verifyToken = async (token: string) => {
    const request = ++epoch.current;
    setAuth({ status: 'checking', user: null });
    try {
      const res = await axios.post('/api/auth/verify', { token });
      if (!isUser(res.data)) throw new Error('Invalid token');
      if (request === epoch.current) setAuth({ status: 'authenticated', user: res.data });
    } catch (error) {
      if (request === epoch.current) void refreshUser();
      throw error;
    }
  };

  const logout = async () => {
    await axios.post('/api/auth/logout');
    ++epoch.current;
    setAuth({ status: 'guest', user: null });
  };

  const authParams = (): Record<string, string> => ({});

  return (
    <AuthContext.Provider value={{ ...auth, requestMagicLink, verifyToken, refreshUser, logout, authParams }}>
      {children}
    </AuthContext.Provider>
  );
};

export const useAuth = () => useContext(AuthContext);
