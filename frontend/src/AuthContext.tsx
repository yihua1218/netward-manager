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
  loading: boolean;
  requestMagicLink: (email: string) => Promise<any>;
  verifyToken: (token: string) => Promise<void>;
  refreshUser: () => Promise<void>;
  logout: () => Promise<void>;
  authParams: () => Record<string, string>;
}

const AuthContext = createContext<AuthContextType>({} as AuthContextType);

export const AuthProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [user, setUser] = useState<User | null>(null);
  const [loading, setLoading] = useState(true);
  const epoch = useRef(0);

  const refreshUser = async () => {
    const request = ++epoch.current;
    localStorage.removeItem('netward_user_email');
    try {
      const res = await axios.get<User | null>('/api/me');
      if (request === epoch.current) setUser(res.data);
    } catch {
      if (request === epoch.current) setUser(null);
    } finally {
      if (request === epoch.current) setLoading(false);
    }
  };

  useEffect(() => {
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
    setLoading(true);
    try {
      const res = await axios.post('/api/auth/verify', { token });
      if (!res.data) throw new Error('Invalid token');
      if (request === epoch.current) setUser(res.data);
    } finally {
      if (request === epoch.current) setLoading(false);
    }
  };

  const logout = async () => {
    await axios.post('/api/auth/logout');
    ++epoch.current;
    setUser(null);
    setLoading(false);
  };

  const authParams = (): Record<string, string> => ({});

  return (
    <AuthContext.Provider value={{ user, loading, requestMagicLink, verifyToken, refreshUser, logout, authParams }}>
      {children}
    </AuthContext.Provider>
  );
};

export const useAuth = () => useContext(AuthContext);
