import React, { createContext, useContext, useEffect, useState } from 'react';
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
  logout: () => void;
  authParams: () => Record<string, string>;
}

const AuthContext = createContext<AuthContextType>({} as AuthContextType);

export const AuthProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [user, setUser] = useState<User | null>(null);
  const [loading, setLoading] = useState(true);

  const refreshUser = async () => {
    const savedEmail = localStorage.getItem('netward_user_email');
    if (!savedEmail) {
      setUser(null);
      setLoading(false);
      return;
    }
    try {
      const res = await axios.get('/api/me', { params: { email: savedEmail } });
      if (res.data) {
        setUser(res.data);
      } else {
        localStorage.removeItem('netward_user_email');
        setUser(null);
      }
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    refreshUser();
  }, []);

  const requestMagicLink = async (email: string) => {
    const res = await axios.post('/api/auth/magic-link', { email });
    return res.data;
  };

  const verifyToken = async (token: string) => {
    setLoading(true);
    try {
      const res = await axios.post('/api/auth/verify', { token });
      if (!res.data) throw new Error('Invalid token');
      setUser(res.data);
      localStorage.setItem('netward_user_email', res.data.email);
    } finally {
      setLoading(false);
    }
  };

  const logout = () => {
    setUser(null);
    localStorage.removeItem('netward_user_email');
  };

  const authParams = (): Record<string, string> => {
    if (!user?.email) return {};
    return { email: user.email };
  };

  return (
    <AuthContext.Provider value={{ user, loading, requestMagicLink, verifyToken, refreshUser, logout, authParams }}>
      {children}
    </AuthContext.Provider>
  );
};

export const useAuth = () => useContext(AuthContext);
